use domain::{
    evidence_lineage::{
        AssertionDefinition, AssertionIdentity, AssertionSemanticVersion, Confidence, EvidenceRef,
        EvidenceScope, LineageRelationKind,
    },
    structure::{canonical_identity, SourceCaptureRef},
};
use serde::{Deserialize, Serialize};

use crate::{
    repositories::{
        evidence_lineage_repo::{AssertionPublication, EvidenceLineageRepo, HeadExpectation},
        source_revision_repo::SourceRevisionRepo,
    },
    DbError, DbResult,
};

use super::{EvidenceDigestRecord, EvidenceDigestRepo};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CapturedEvidenceDigest {
    pub capture: SourceCaptureRef,
    pub digest: EvidenceDigestRecord,
}

impl CapturedEvidenceDigest {
    pub fn logical_key(&self) -> DbResult<String> {
        canonical_identity(
            "captured-evidence-digest-v1",
            &(
                &self.capture,
                &self.digest.scope,
                &self.digest.algorithm,
                &self.digest.file_id,
                self.digest.partition_index,
            ),
        )
        .map_err(model_error)
    }

    pub fn assertion(&self) -> DbResult<AssertionSemanticVersion> {
        self.capture.validate().map_err(model_error)?;
        if self.digest.case_id != self.capture.source.case_id
            || self.digest.data_source_id.as_deref() != Some(self.capture.source.source_id.as_str())
            || self.digest.status != "completed"
        {
            return Err(DbError::System("digest capture binding is invalid".into()));
        }
        AssertionSemanticVersion::new(AssertionDefinition {
            case_id: self.capture.source.case_id.clone(),
            logical_key: self.logical_key()?,
            subject: EvidenceRef::source_revision(self.capture.source.clone())
                .map_err(model_error)?,
            predicate: "explicit-evidence-digest".into(),
            scope: EvidenceScope::subject(),
            native_versions: vec![],
            fixed_inputs: vec![],
            support_groups: vec![],
            confidence: Confidence::Proven,
            assessment_rule: "explicit-digest-current-capture-v1".into(),
            parser_id: "evidence.digest".into(),
            parser_version: "1".into(),
            policy_version: "captured-evidence-digest-v1".into(),
            payload: serde_json::to_value(self).map_err(model_error)?,
        })
        .map_err(model_error)
    }
}

impl<M: crate::CaseAccessMode> EvidenceDigestRepo<'_, M> {
    /// Publish immutable capture provenance and its current-query projection atomically.
    pub fn publish_captured(&self, value: &CapturedEvidenceDigest) -> DbResult<AssertionIdentity>
    where
        M: crate::CaseWriteMode,
    {
        let version = value.assertion()?;
        let transaction = rusqlite::Transaction::new_unchecked(
            self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )?;
        let revisions = SourceRevisionRepo::<M>::from_conn(&transaction);
        revisions.require_current(&value.capture.source)?;
        let (source, content) = revisions.current(
            &value.capture.source.case_id,
            &value.capture.source.source_id,
        )?;
        if source != value.capture.source || content.acquisition_id != value.capture.acquisition_id
        {
            return Err(DbError::SourceRevisionChanged);
        }
        let lineage = EvidenceLineageRepo::<M>::from_conn(&transaction);
        let head = lineage
            .head(
                &value.capture.source.case_id,
                version.identity().logical_key(),
            )
            .map_err(model_error)?;
        lineage
            .publish_in_transaction_raw(
                &transaction,
                &AssertionPublication {
                    version: &version,
                    relation: LineageRelationKind::Observation,
                    head: head.as_ref().map_or(HeadExpectation::Absent, |head| {
                        HeadExpectation::Version(&head.identity)
                    }),
                    actor_id: "local",
                    projections: &[],
                },
            )
            .map_err(model_error)?;
        self.upsert_in_transaction(&transaction, &value.digest)?;
        transaction.commit()?;
        Ok(version.identity().clone())
    }
}

fn model_error(error: impl std::fmt::Display) -> DbError {
    DbError::System(error.to_string())
}
