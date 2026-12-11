use std::{
    collections::{BTreeSet, VecDeque},
    sync::Arc,
};

use domain::evidence_lineage::{
    AssertionSemanticVersion, EvidenceKind, EvidenceRef, ExecutionEvidenceLink,
};
use domain::structure::{RunKey, RunOwner, SourceRevisionRef};
use rusqlite::params;

use crate::repositories::source_revision_repo::SourceRevisionRepo;
use crate::repositories::storage_object_repo::StorageObjectRepo;
use crate::repositories::structure_receipt_repo::{StoredStructureReceipt, StructureReceiptRepo};

use super::execution_activity::{ExecutionActivity, RangeSource};
use super::{
    EvidenceLineageRepo, LineageRepoError, LineageRepoResult, ProjectionExecutionAuthority,
    SnapshotExecutionEvidence,
};

impl EvidenceLineageRepo<'_> {
    pub(super) fn require_execution(
        &self,
        link: &ExecutionEvidenceLink,
        evidence: Option<&SnapshotExecutionEvidence>,
        mut projection: Option<&mut ProjectionExecutionAuthority<'_, '_>>,
        published: Option<&AssertionSemanticVersion>,
    ) -> LineageRepoResult<()> {
        if let Some(authority) = projection.as_deref_mut() {
            authority
                .validation
                .require_available(self, link.subject())?;
        } else {
            self.require_reference(link.subject())?;
        }
        let (receipt, activity, validate_dependencies, range_source) =
            if let Some(authority) = projection.as_deref_mut() {
                if matches!(authority.receipt.as_ref(), StoredStructureReceipt::Range(_))
                    && authority.range_source.is_none()
                {
                    authority.range_source =
                        Some(Arc::new(self.range_source(link, &authority.activity)?));
                }
                (
                    Arc::clone(&authority.receipt),
                    Arc::clone(&authority.activity),
                    false,
                    authority.range_source.clone(),
                )
            } else {
                let newly_recorded = self.store_receipt(link.verification().receipt())?;
                let owner = RunOwner {
                    key: RunKey {
                        case_id: link.subject().case_id().into(),
                        run_id: link.run_id().into(),
                    },
                    attempt_id: link.attempt().attempt_id.clone(),
                    owner_id: link.attempt().owner.clone(),
                };
                let receipt = StructureReceiptRepo::new(self.conn)
                    .get_for_run(&owner, link.verification().receipt().id())?
                    .ok_or(LineageRepoError::Binding(
                        "execution native receipt association",
                    ))?;
                (
                    Arc::new(receipt),
                    Arc::new(self.execution_activity(link)?),
                    !newly_recorded,
                    None,
                )
            };
        super::receipt_validation::require_structure_reference(
            link.verification().receipt(),
            &receipt,
        )?;
        if validate_dependencies
            && SourceRevisionRepo::new(self.conn).dependency_revisions(receipt.source_revision())?
                != receipt.dependency_revisions()
        {
            return Err(LineageRepoError::Binding("receipt dependency closure"));
        }
        if receipt.attempt() != link.attempt() {
            return Err(LineageRepoError::Binding("execution receipt attempt"));
        }
        if projection.is_none() {
            self.require_current_execution_owner(link)?;
        }
        self.require_claim_receipt(
            link,
            &receipt,
            activity.as_ref(),
            evidence,
            published,
            range_source.as_deref(),
        )?;
        if let Some(authority) = projection {
            authority
                .validation
                .require_receipt_inputs(self, link.subject())?;
        } else {
            self.require_receipt_inputs(link, receipt.dependency_revisions())?;
        }
        Ok(())
    }

    fn require_current_execution_owner(
        &self,
        link: &ExecutionEvidenceLink,
    ) -> LineageRepoResult<()> {
        let active: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM structure_runs AS run
             JOIN structure_run_attempts AS attempt ON attempt.case_id=run.case_id
                AND attempt.run_id=run.run_id AND attempt.attempt_id=run.current_attempt_id
             WHERE run.case_id=?1 AND run.run_id=?2 AND run.current_attempt_id=?3
                AND run.owner_id=?4 AND attempt.owner_id=?4)",
            params![
                link.subject().case_id(),
                link.run_id(),
                link.attempt().attempt_id,
                link.attempt().owner
            ],
            |row| row.get(0),
        )?;
        if !active {
            return Err(LineageRepoError::Binding("execution current run owner"));
        }
        Ok(())
    }

    fn require_claim_receipt(
        &self,
        link: &ExecutionEvidenceLink,
        receipt: &StoredStructureReceipt,
        activity: &ExecutionActivity,
        evidence: Option<&SnapshotExecutionEvidence>,
        published: Option<&AssertionSemanticVersion>,
        range_source: Option<&RangeSource>,
    ) -> LineageRepoResult<()> {
        let claim = link.verification();
        match receipt {
            StoredStructureReceipt::Range(receipt) => {
                self.require_range_claim(link, receipt, activity, range_source)?;
            }
            StoredStructureReceipt::Snapshot(receipt) => {
                self.require_snapshot_claim(link, receipt, activity, evidence)?;
            }
        }
        if let Some(identity) = link.subject().assertion_identity() {
            let version = self.assertion_version(identity, published)?;
            let definition = version.definition();
            if definition
                .subject
                .generation()
                .is_some_and(|generation| generation != claim.receipt().generation())
            {
                return Err(LineageRepoError::Binding("assertion receipt generation"));
            }
            if definition.subject.kind() == EvidenceKind::Target {
                let target = activity.subject.target().ok_or(LineageRepoError::Binding(
                    "target assertion requires a target activity",
                ))?;
                if definition.subject.local_id()
                    != Some(
                        target
                            .identity()
                            .map_err(|_| LineageRepoError::Invalid("activity target"))?
                            .as_str(),
                    )
                {
                    return Err(LineageRepoError::Binding("assertion target selector"));
                }
            }
            let policy = match receipt {
                StoredStructureReceipt::Range(receipt) => &receipt.policy_version,
                StoredStructureReceipt::Snapshot(receipt) => &receipt.policy_version,
            };
            if claim.scope() != &definition.scope || policy != &definition.policy_version {
                return Err(LineageRepoError::Binding(
                    "assertion verification scope or policy",
                ));
            }
            if definition
                .subject
                .source()
                .is_some_and(|source| source != receipt.source_revision())
            {
                return Err(LineageRepoError::Binding("assertion receipt source"));
            }
        } else {
            let target = activity.subject.target().ok_or(LineageRepoError::Binding(
                "target execution requires a target activity",
            ))?;
            if link.subject().local_id()
                != Some(
                    target
                        .identity()
                        .map_err(|_| LineageRepoError::Invalid("activity target"))?
                        .as_str(),
                )
            {
                return Err(LineageRepoError::Binding("target receipt identity"));
            }
        }
        Ok(())
    }

    fn require_receipt_inputs(
        &self,
        link: &ExecutionEvidenceLink,
        dependencies: &[SourceRevisionRef],
    ) -> LineageRepoResult<()> {
        let mut pending = VecDeque::from([link.subject().clone()]);
        let mut visited = BTreeSet::new();
        while let Some(reference) = pending.pop_front() {
            if !visited.insert(reference.canonical_id()?) {
                continue;
            }
            if visited.len() > 4096 {
                return Err(LineageRepoError::Limit("execution input references"));
            }
            self.require_input_source(&reference, dependencies)?;
            if let Some(identity) = reference.assertion_identity() {
                pending.push_back(
                    self.assertion_subject(identity)?
                        .ok_or(LineageRepoError::NotFound("execution input assertion"))?,
                );
                let mut statement = self.conn.prepare(
                    "SELECT input.value FROM provenance_assertion_versions AS assertion,
                        json_each(assertion.version_json,'$.definition.fixedInputs') AS input
                     WHERE assertion.case_id=?1 AND assertion.version_id=?2",
                )?;
                let inputs = statement
                    .query_map(params![identity.case_id(), identity.version_id()], |row| {
                        row.get::<_, String>(0)
                    })?;
                for input in inputs {
                    pending.push_back(super::storage::decode(&input?)?);
                }
            }
        }
        Ok(())
    }

    pub(super) fn require_input_source(
        &self,
        reference: &EvidenceRef,
        dependencies: &[SourceRevisionRef],
    ) -> LineageRepoResult<()> {
        if reference
            .source()
            .is_some_and(|source| !dependencies.contains(source))
        {
            return Err(LineageRepoError::Binding("execution fixed source inputs"));
        }
        if let Some(id) = reference.object_version_id() {
            let version = StorageObjectRepo::new(self.conn)
                .version_by_id(reference.case_id(), &id.0)?
                .ok_or(LineageRepoError::NotFound("execution object version"))?;
            if version
                .parent_source_revisions
                .iter()
                .any(|parent| !dependencies.contains(parent))
            {
                return Err(LineageRepoError::Binding("execution object parent inputs"));
            }
        }
        Ok(())
    }
}
