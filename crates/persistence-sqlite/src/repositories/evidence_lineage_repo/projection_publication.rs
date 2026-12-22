use domain::evidence_lineage::{AssertionIdentity, EvidenceKind, ExecutionEvidenceLink};
use rusqlite::Transaction;
use std::collections::{BTreeMap, BTreeSet};

use super::prepared_projection::{PreparedProjectionBatch, PreparedProjectionItem};
use super::projection_validation::PublicationValidation;
use super::{
    storage, AssertionHeadChange, AssertionPublication, AssertionPublicationResult,
    EvidenceLineageRepo, HeadExpectation, LineageRepoError, LineageRepoResult,
    ProjectionExecutionAuthority, SnapshotExecutionEvidence,
};

const PROJECTION_HEAD_CHUNK: usize = 500;

impl<M: crate::CaseAccessMode> EvidenceLineageRepo<'_, M> {
    #[cfg(feature = "test-fixtures")]
    pub fn publish_projection_execution_in_transaction(
        &self,
        transaction: &crate::CaseWriteTx<'_>,
        publication: &AssertionPublication<'_>,
        link: &ExecutionEvidenceLink,
        evidence: Option<&SnapshotExecutionEvidence>,
        authority: &mut ProjectionExecutionAuthority<'_, '_>,
    ) -> LineageRepoResult<AssertionPublicationResult>
    where
        M: crate::CaseWriteMode,
    {
        self.publish_projection_execution_in_transaction_raw(
            transaction.transaction(),
            publication,
            link,
            evidence,
            authority,
        )
    }

    #[cfg(feature = "test-fixtures")]
    fn publish_projection_execution_in_transaction_raw(
        &self,
        transaction: &Transaction<'_>,
        publication: &AssertionPublication<'_>,
        link: &ExecutionEvidenceLink,
        evidence: Option<&SnapshotExecutionEvidence>,
        authority: &mut ProjectionExecutionAuthority<'_, '_>,
    ) -> LineageRepoResult<AssertionPublicationResult>
    where
        M: crate::CaseWriteMode,
    {
        self.require_transaction(transaction)?;
        authority.refresh_validation(self)?;
        let result = storage::atomic(transaction, || {
            self.publish_projection_execution_body(
                transaction,
                (
                    publication,
                    self.row_head(
                        publication.version.identity().case_id(),
                        publication.version.identity().logical_key(),
                    )?,
                ),
                link,
                evidence,
                authority,
                None,
            )
        });
        authority
            .validation
            .finish(transaction.total_changes(), result.is_ok());
        result
    }

    #[cfg(feature = "test-fixtures")]
    pub fn publish_prepared_projection_batch_in_transaction(
        &self,
        transaction: &crate::CaseWriteTx<'_>,
        batch: &PreparedProjectionBatch,
        actor_id: &str,
        evidence: Option<&SnapshotExecutionEvidence>,
        authority: &mut ProjectionExecutionAuthority<'_, '_>,
    ) -> LineageRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.publish_prepared_projection_batch_in_transaction_raw(
            transaction.transaction(),
            batch,
            actor_id,
            evidence,
            authority,
        )
    }

    #[cfg(feature = "test-fixtures")]
    fn publish_prepared_projection_batch_in_transaction_raw(
        &self,
        transaction: &Transaction<'_>,
        batch: &PreparedProjectionBatch,
        actor_id: &str,
        evidence: Option<&SnapshotExecutionEvidence>,
        authority: &mut ProjectionExecutionAuthority<'_, '_>,
    ) -> LineageRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        // This entry also serves callers which can recover inside their transaction.
        self.publish_prepared_projection_body(
            transaction,
            batch,
            actor_id,
            evidence,
            authority,
            true,
        )
    }

    /// The enclosing page transaction must abort if this returns an error.
    pub fn publish_prepared_projection_in_page(
        &self,
        tx: &crate::CaseWriteTx<'_>,
        batch: &PreparedProjectionBatch,
        actor_id: &str,
        evidence: Option<&SnapshotExecutionEvidence>,
        authority: &mut ProjectionExecutionAuthority<'_, '_>,
    ) -> LineageRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        let result = self.publish_prepared_projection_body(
            tx.transaction(),
            batch,
            actor_id,
            evidence,
            authority,
            false,
        );
        // The controlled session must not checkpoint this authority even if a
        // future caller accidentally catches an unprotected partial write.
        authority.effects.incomplete_write |= result.is_err();
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn publish_prepared_projection_body(
        &self,
        transaction: &Transaction<'_>,
        batch: &PreparedProjectionBatch,
        actor_id: &str,
        evidence: Option<&SnapshotExecutionEvidence>,
        authority: &mut ProjectionExecutionAuthority<'_, '_>,
        protect_batch: bool,
    ) -> LineageRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.require_transaction(transaction)?;
        if batch.binding() != authority.binding() {
            return Err(LineageRepoError::Binding("projection execution authority"));
        }
        authority.refresh_validation(self)?;
        let profile = tracing::enabled!(target: "meow_import_postprocess", tracing::Level::TRACE);
        let initial_changes = profile.then(|| transaction.total_changes());
        let mut head_queries = 0_u64;
        let mut head_time = std::time::Duration::ZERO;
        let mut publication_time = std::time::Duration::ZERO;
        let mut operation = || {
            let mut heads =
                self.prefetch_projection_heads(batch, profile, &mut head_queries, &mut head_time)?;
            let mut visited = BTreeSet::new();
            for item in batch.items() {
                let identity = item.version.identity();
                let key = (identity.case_id(), identity.logical_key());
                let head = if visited.insert(key) {
                    heads.remove(&key)
                } else {
                    // Earlier items for this key can advance the persisted head.
                    // A version's ledger sequence is not the head-history sequence.
                    let start = profile.then(std::time::Instant::now);
                    head_queries += 1;
                    let current = self.row_head(key.0, key.1);
                    if let Some(start) = start {
                        head_time += start.elapsed();
                    }
                    current?
                };
                let start_publication = profile.then(std::time::Instant::now);
                let publication = self.publish_projection_execution_body(
                    transaction,
                    (
                        &AssertionPublication {
                            version: &item.version,
                            relation: item.relation,
                            head: head.as_ref().map_or(HeadExpectation::Absent, |head| {
                                HeadExpectation::Version(&head.identity)
                            }),
                            actor_id,
                            projections: &[],
                        },
                        head.clone(),
                    ),
                    &item.link,
                    evidence,
                    authority,
                    Some(item),
                );
                if let Some(start) = start_publication {
                    publication_time += start.elapsed();
                }
                publication?;
            }
            Ok(())
        };
        let result = if protect_batch {
            storage::atomic(transaction, operation)
        } else {
            operation()
        };
        if let Some(initial_changes) = initial_changes {
            tracing::trace!(
                target: "meow_import_postprocess",
                stage = "lineagePublicationBatch",
                succeeded = result.is_ok(),
                batches = 1_u64,
                head_queries,
                head_ns = u64::try_from(head_time.as_nanos()).unwrap_or(u64::MAX),
                publication_body_ns = u64::try_from(publication_time.as_nanos()).unwrap_or(u64::MAX),
                sqlite_row_changes = transaction.total_changes().saturating_sub(initial_changes),
                "lineage publication batch measured inside SQLite transaction"
            );
        }
        authority
            .validation
            .finish(transaction.total_changes(), result.is_ok());
        result
    }

    fn prefetch_projection_heads<'a>(
        &self,
        batch: &'a PreparedProjectionBatch,
        profile: bool,
        head_queries: &mut u64,
        head_time: &mut std::time::Duration,
    ) -> LineageRepoResult<BTreeMap<(&'a str, &'a str), AssertionHeadChange>> {
        let mut keys_by_case = BTreeMap::<&str, BTreeSet<&str>>::new();
        for item in batch.items() {
            let identity = item.version.identity();
            keys_by_case
                .entry(identity.case_id())
                .or_default()
                .insert(identity.logical_key());
        }
        let start_head = profile.then(std::time::Instant::now);
        let mut heads = BTreeMap::new();
        for (case_id, keys) in keys_by_case {
            let keys = keys.into_iter().collect::<Vec<_>>();
            for keys in keys.chunks(PROJECTION_HEAD_CHUNK) {
                *head_queries += 1;
                heads.extend(self.projection_heads(case_id, keys)?);
            }
        }
        if let Some(start) = start_head {
            *head_time += start.elapsed();
        }
        Ok(heads)
    }

    fn projection_heads<'a>(
        &self,
        case_id: &'a str,
        keys: &[&'a str],
    ) -> LineageRepoResult<BTreeMap<(&'a str, &'a str), AssertionHeadChange>> {
        storage::text(case_id)?;
        for key in keys {
            storage::text(key)?;
        }
        let sql = format!(
            "SELECT head.logical_key, head.version_id, history.previous_version_id, head.ledger_sequence
             FROM provenance_assertion_heads AS head JOIN provenance_assertion_head_history AS history
               ON history.case_id=head.case_id AND history.ledger_sequence=head.ledger_sequence
             WHERE head.case_id=? AND head.logical_key IN ({})",
            vec!["?"; keys.len()].join(",")
        );
        // Cache only the stable full-chunk SQL. Arbitrary tail lengths would
        // evict hotter publication statements from the same connection cache.
        let mut full;
        let mut tail;
        let statement = if keys.len() == PROJECTION_HEAD_CHUNK {
            full = self.conn.prepare_cached(&sql)?;
            &mut *full
        } else {
            tail = self.conn.prepare(&sql)?;
            &mut tail
        };
        let mut rows = statement.query(rusqlite::params_from_iter(
            std::iter::once(case_id).chain(keys.iter().copied()),
        ))?;
        let mut result = BTreeMap::new();
        while let Some(row) = rows.next()? {
            let db_key: String = row.get(0)?;
            let key = keys[keys
                .binary_search(&db_key.as_str())
                .map_err(|_| LineageRepoError::Binding("projection head logical key"))?];
            let version: String = row.get(1)?;
            let previous: Option<String> = row.get(2)?;
            result.insert(
                (case_id, key),
                AssertionHeadChange {
                    identity: AssertionIdentity::new(case_id, key, version)?,
                    previous: previous
                        .map(|value| AssertionIdentity::new(case_id, key, value))
                        .transpose()?,
                    ledger_sequence: row.get(3)?,
                },
            );
        }
        Ok(result)
    }

    fn publish_projection_execution_body(
        &self,
        transaction: &Transaction<'_>,
        selected: (&AssertionPublication<'_>, Option<AssertionHeadChange>),
        link: &ExecutionEvidenceLink,
        evidence: Option<&SnapshotExecutionEvidence>,
        authority: &mut ProjectionExecutionAuthority<'_, '_>,
        prepared: Option<&PreparedProjectionItem>,
    ) -> LineageRepoResult<AssertionPublicationResult>
    where
        M: crate::CaseWriteMode,
    {
        let (publication, head) = selected;
        authority.require_link(transaction, link)?;
        if link.subject().assertion_identity() != Some(publication.version.identity()) {
            return Err(LineageRepoError::Binding(
                "projection publication assertion",
            ));
        }
        if let Some(evidence) = evidence {
            evidence.require_complete()?;
        }
        let version_start = authority.validation.timing_clock();
        let published = self.publish_body(
            transaction,
            publication,
            PublicationValidation::Projection(&mut authority.validation, head),
            prepared,
        )?;
        authority.validation.record_version_write(version_start);
        if published.created
            && publication.relation.requires_input()
            && matches!(
                publication.version.definition().subject.kind(),
                EvidenceKind::File
                    | EvidenceKind::Artifact
                    | EvidenceKind::Timeline
                    | EvidenceKind::Report
                    | EvidenceKind::Finding
            )
        {
            let id = publication.version.definition().subject.canonical_id()?;
            authority.validation.invalidate_output_id(&id);
            if authority.effects.outputs.len() < 4096 {
                authority.effects.outputs.insert(id);
            } else {
                authority.validation.record_output_limit_hit();
                authority.effects.reset = true;
            }
        }
        authority
            .validation
            .require_published(self, publication.version)?;
        let execution_start = authority.validation.timing_clock();
        self.record_execution_body(
            transaction,
            link,
            publication.actor_id,
            evidence,
            Some(&mut *authority),
            Some(publication.version),
            prepared.map(|item| (item.link_json.as_str(), item.assertion_ref_id.as_str())),
        )?;
        authority.validation.record_execution_write(execution_start);
        Ok(published)
    }
}
