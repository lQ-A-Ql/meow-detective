use domain::evidence_lineage::EvidenceRef;
use domain::structure::canonical_identity_digest;
use rusqlite::{params, OptionalExtension, Transaction, TransactionBehavior};

use super::projection_validation::PublicationValidation;
use super::{
    audit, storage, AssertionPublication, AssertionPublicationResult, EvidenceLineageRepo,
    LineageRepoError, LineageRepoResult,
};

impl EvidenceLineageRepo<'_> {
    pub fn publish(
        &self,
        publication: &AssertionPublication<'_>,
    ) -> LineageRepoResult<AssertionPublicationResult> {
        let tx = Transaction::new_unchecked(self.conn, TransactionBehavior::Immediate)?;
        let result = self.publish_in_transaction(&tx, publication)?;
        tx.commit()?;
        Ok(result)
    }

    pub fn publish_in_transaction(
        &self,
        tx: &Transaction<'_>,
        publication: &AssertionPublication<'_>,
    ) -> LineageRepoResult<AssertionPublicationResult> {
        self.require_transaction(tx)?;
        storage::atomic(tx, || {
            self.publish_body(tx, publication, PublicationValidation::Ordinary)
        })
    }

    pub(super) fn publish_body(
        &self,
        tx: &Transaction<'_>,
        publication: &AssertionPublication<'_>,
        mut validation: PublicationValidation<'_>,
    ) -> LineageRepoResult<AssertionPublicationResult> {
        let version = publication.version;
        let identity = version.identity();
        storage::require_case(self.conn, identity.case_id())?;
        storage::text(publication.actor_id)?;
        if publication.projections.len() > 16 {
            return Err(LineageRepoError::Limit("projection requests"));
        }
        let current_head = if let PublicationValidation::Projection(_, current) = &validation {
            Self::validate_head(identity, publication.head, current.as_ref())?;
            current.clone()
        } else {
            self.check_head(identity, publication.head)?
        };
        let json = storage::encode(version)?;
        let relation = storage::tag(&publication.relation)?;
        let prior: Option<(String, String, u64)> = self
            .conn
            .prepare_cached(
                "SELECT version_json,relation_kind,ledger_sequence FROM provenance_assertion_versions
                 WHERE case_id=?1 AND version_id=?2",
            )?
            .query_row(
                params![identity.case_id(), identity.version_id()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let validated = !matches!(validation, PublicationValidation::Ordinary);
        let created = prior.is_none();
        let ledger_sequence = if let Some((prior_body, prior_relation, sequence)) = prior {
            if prior_body != json || prior_relation != relation {
                return Err(LineageRepoError::Conflict("assertion version"));
            }
            sequence
        } else {
            self.insert_version(tx, publication, &json, &mut validation)?
        };
        if !created && validated {
            self.store_publication_reference(&version.definition().subject, &mut validation)?;
            for input in &version.definition().fixed_inputs {
                self.store_publication_reference(input, &mut validation)?;
            }
        }
        let head_changed = self.advance_head(
            tx,
            identity,
            publication.head,
            publication.actor_id,
            created || validated,
            current_head.as_ref(),
        )?;
        let projection_intent_ids = if publication.projections.is_empty() {
            Vec::new()
        } else {
            let manifest = canonical_identity_digest(
                "evidence-lineage-publication-manifest-v1",
                &(version, publication.relation),
            )?;
            self.create_projection_intents(
                identity,
                &manifest,
                ledger_sequence,
                publication.projections,
            )?
        };
        Ok(AssertionPublicationResult {
            created,
            head_changed,
            ledger_sequence,
            projection_intent_ids,
        })
    }

    fn insert_version(
        &self,
        tx: &Transaction<'_>,
        publication: &AssertionPublication<'_>,
        json: &str,
        validation: &mut PublicationValidation<'_>,
    ) -> LineageRepoResult<u64> {
        let version = publication.version;
        let identity = version.identity();
        let definition = version.definition();
        let subject_id = self.store_publication_reference(&definition.subject, validation)?;
        for input in &definition.fixed_inputs {
            self.store_publication_reference(input, validation)?;
        }
        let links = self.prepare_support_links(version, publication.relation)?;
        self.require_no_dependency_cycle(&links)?;
        let sequence = audit::append(
            tx,
            identity.case_id(),
            publication.actor_id,
            crate::repositories::audit_repo::AuditAction::LineageAssertionPublish,
            identity.version_id(),
            &serde_json::json!({
                "versionId": identity.version_id(),
                "contentSha256": version.content_sha256(),
                "subjectRefId": subject_id,
                "relation": publication.relation,
            }),
        )?;
        self.conn
            .prepare_cached(
                "INSERT INTO provenance_assertion_versions(
                case_id,version_id,logical_key,subject_ref_id,relation_kind,
                content_sha256,version_json,ledger_sequence
             ) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
            )?
            .execute(params![
                identity.case_id(),
                identity.version_id(),
                identity.logical_key(),
                subject_id,
                storage::tag(&publication.relation)?,
                version.content_sha256(),
                json,
                sequence,
            ])?;
        self.store_reference_body(&EvidenceRef::assertion(identity.clone())?)?;
        self.store_support_links(&links, sequence)?;
        Ok(sequence)
    }
}
