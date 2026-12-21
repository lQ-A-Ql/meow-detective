use domain::evidence_lineage::{
    AssertionSemanticVersion, EvidenceRef, ExecutionEvidenceLink, LineageSnapshot,
};
use domain::structure::canonical_identity_digest;
use rusqlite::{params, OptionalExtension, Transaction, TransactionBehavior};

use super::{
    archive::{Index, Lookup},
    audit, storage, EvidenceLineageRepo, LineagePage, LineagePageRequest, LineageRepoError,
    LineageRepoResult, ProjectionExecutionAuthority, SnapshotExecutionEvidence,
};

impl<M: crate::CaseAccessMode> EvidenceLineageRepo<'_, M> {
    pub fn record_execution(
        &self,
        link: &ExecutionEvidenceLink,
        actor_id: &str,
    ) -> LineageRepoResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        let tx = Transaction::new_unchecked(self.conn, TransactionBehavior::Immediate)?;
        let inserted = self.record_execution_in_transaction_raw(&tx, link, actor_id)?;
        tx.commit()?;
        Ok(inserted)
    }

    pub fn record_execution_in_transaction(
        &self,
        tx: &crate::CaseWriteTx<'_>,
        link: &ExecutionEvidenceLink,
        actor_id: &str,
    ) -> LineageRepoResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        self.record_execution_in_transaction_raw(tx.transaction(), link, actor_id)
    }

    pub(crate) fn record_execution_in_transaction_raw(
        &self,
        tx: &Transaction<'_>,
        link: &ExecutionEvidenceLink,
        actor_id: &str,
    ) -> LineageRepoResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        storage::atomic(tx, || {
            self.record_execution_body(tx, link, actor_id, None, None, None, None)
        })
    }

    pub fn record_snapshot_execution_in_transaction(
        &self,
        tx: &crate::CaseWriteTx<'_>,
        link: &ExecutionEvidenceLink,
        actor_id: &str,
        evidence: &SnapshotExecutionEvidence,
    ) -> LineageRepoResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        self.record_snapshot_execution_in_transaction_raw(
            tx.transaction(),
            link,
            actor_id,
            evidence,
        )
    }

    pub(crate) fn record_snapshot_execution_in_transaction_raw(
        &self,
        tx: &Transaction<'_>,
        link: &ExecutionEvidenceLink,
        actor_id: &str,
        evidence: &SnapshotExecutionEvidence,
    ) -> LineageRepoResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        evidence.require_complete()?;
        storage::atomic(tx, || {
            self.record_execution_body(tx, link, actor_id, Some(evidence), None, None, None)
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn record_execution_body(
        &self,
        tx: &Transaction<'_>,
        link: &ExecutionEvidenceLink,
        actor_id: &str,
        evidence: Option<&SnapshotExecutionEvidence>,
        mut projection: Option<&mut ProjectionExecutionAuthority<'_, '_>>,
        published: Option<&AssertionSemanticVersion>,
        prepared_link: Option<(&str, &str)>,
    ) -> LineageRepoResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        self.require_transaction(tx)?;
        storage::text(actor_id)?;
        let owned_json;
        let json = match prepared_link {
            Some((json, _)) => json,
            None => {
                owned_json = storage::encode(link)?;
                owned_json.as_str()
            }
        };
        if let Some(prior) = self.row_execution_link(link.subject().case_id(), link.id())? {
            if prior != *link {
                return Err(LineageRepoError::Conflict("execution evidence link"));
            }
            return Ok(false);
        }
        self.require_execution(link, evidence, projection.as_deref_mut(), published)?;
        let (subject_id, receipt_key) = if let Some(authority) = projection {
            let subject_id = match prepared_link {
                Some((_, subject_id)) => subject_id.to_owned(),
                None => link.subject().canonical_id()?,
            };
            (subject_id, authority.receipt_key.clone())
        } else {
            (
                self.store_reference_body(link.subject())?,
                self.store_reference_body(&EvidenceRef::receipt(
                    link.verification().receipt().clone(),
                )?)?,
            )
        };
        let sequence = audit::append(
            tx,
            link.subject().case_id(),
            actor_id,
            crate::repositories::audit_repo::AuditAction::LineageExecutionRecord,
            link.id(),
            &serde_json::json!({
                "linkId":link.id(),"subjectRefId":subject_id,"receiptRefId":receipt_key,
                "runId":link.run_id(),"workKey":link.work_key(),
            }),
        )?;
        self.conn
            .prepare_cached(
                "INSERT INTO execution_evidence_links(
                    case_id,link_id,subject_ref_id,receipt_key,run_id,attempt_id,owner_id,
                    work_key,link_json,ledger_sequence
             ) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            )?
            .execute(params![
                link.subject().case_id(),
                link.id(),
                subject_id,
                receipt_key,
                link.run_id(),
                link.attempt().attempt_id,
                link.attempt().owner,
                link.work_key(),
                json,
                sequence,
            ])?;
        Ok(true)
    }

    pub fn execution_link(
        &self,
        case_id: &str,
        link_id: &str,
    ) -> LineageRepoResult<Option<ExecutionEvidenceLink>> {
        if let Some(link) = self.row_execution_link(case_id, link_id)? {
            return Ok(Some(link));
        }
        self.archive_execution(case_id, link_id)
    }

    fn row_execution_link(
        &self,
        case_id: &str,
        link_id: &str,
    ) -> LineageRepoResult<Option<ExecutionEvidenceLink>> {
        storage::text(case_id)?;
        storage::text(link_id)?;
        self.conn
            .prepare_cached(
                "SELECT link_json FROM execution_evidence_links WHERE case_id=?1 AND link_id=?2",
            )?
            .query_row(params![case_id, link_id], |row| row.get::<_, String>(0))
            .optional()?
            .map(|json| {
                let link: ExecutionEvidenceLink = storage::decode(&json)?;
                if link.id() != link_id || link.subject().case_id() != case_id {
                    return Err(LineageRepoError::Conflict("execution link identity"));
                }
                Ok(link)
            })
            .transpose()
    }

    pub fn executions(
        &self,
        subject: &EvidenceRef,
        snapshot: &LineageSnapshot,
        page: LineagePageRequest,
    ) -> LineageRepoResult<LineagePage<ExecutionEvidenceLink>> {
        storage::consistent_read(self.conn, || self.execution_page(subject, snapshot, page))
    }

    fn execution_page(
        &self,
        subject: &EvidenceRef,
        snapshot: &LineageSnapshot,
        page: LineagePageRequest,
    ) -> LineageRepoResult<LineagePage<ExecutionEvidenceLink>> {
        self.require_query_case(subject.case_id(), snapshot)?;
        let fingerprint = canonical_identity_digest(
            "lineage-execution-query-v1",
            &(subject, snapshot, page.limit, page.max_bytes),
        )?;
        page.validate(&fingerprint, snapshot.high_water())?;
        let (after, after_id) = page.after();
        self.merged_page(Lookup{case:subject.case_id(),index:Index::ByAssertion,key:&subject.canonical_id()?,source:subject.source()},
            "SELECT ledger_sequence,link_id,length(CAST(link_json AS BLOB)),link_json
             FROM execution_evidence_links WHERE case_id=?1 AND subject_ref_id=?2 AND ledger_sequence<=?3
                AND (ledger_sequence>?4 OR (ledger_sequence=?4 AND link_id>?5))
             ORDER BY ledger_sequence,link_id LIMIT ?6",
            params![subject.case_id(),subject.canonical_id()?,snapshot.high_water(),after,after_id,u32::from(page.limit)+1],
            &page,snapshot.high_water(),fingerprint,|row| {
                let json: String=row.get(3)?;
                let link: ExecutionEvidenceLink=storage::decode(&json)?;
                if link.subject()!=subject {
                    return Err(LineageRepoError::Conflict("execution subject"));
                }
                Ok(link)
            }, |r,_| {
                if r.execution.subject()!=subject {return Err(LineageRepoError::Conflict("archive execution subject"));}
                Ok(vec![(r.execution.id().into(),storage::encode(&r.execution)?.len(),r.execution)])
            },
        )
    }
}
