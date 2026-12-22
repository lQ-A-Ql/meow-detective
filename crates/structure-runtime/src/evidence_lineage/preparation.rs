use std::{ops::Deref, path::Path, sync::atomic::AtomicBool};

use domain::evidence_lineage::ReceiptRef;
use domain::structure::{RunOwner, StructureResourcePolicy};
use persistence_source::analysis_results::SourcePageStorage;
use persistence_sqlite::repositories::SnapshotExecutionEvidence;

use crate::structure_runtime::{
    native_catalog::NativeNamespacePages, ActivityDefinition, ActivityOutput, ActivityProof,
    NativeActivityResult, RuntimeError,
};
use source_kernel::{resources::Resources, source_runtime::FileNamespaceSnapshot};

use super::{
    encoded_fact::EncodedLineageFact,
    page_writer::{PageWriter, SealedPages},
    pages::{LineageBinding, LineageManifest},
    LineagePublicationError, LineagePublicationResult,
};

pub struct PreparedLineage {
    pub(super) pages: SealedPages,
    pub(super) snapshot: Option<SnapshotExecutionEvidence>,
}

pub(super) struct LineagePreparation<'storage> {
    binding: LineageBinding,
    pub(super) native: &'storage SourcePageStorage,
    writer: PageWriter,
    pub snapshot: Option<SnapshotExecutionEvidence>,
    deadline_unix_ms: Option<u64>,
}

impl Deref for LineagePreparation<'_> {
    type Target = LineageBinding;

    fn deref(&self) -> &Self::Target {
        &self.binding
    }
}

pub(crate) fn worker_resources(
    output: &ActivityOutput,
    page_bytes: u64,
) -> Result<Option<Resources>, RuntimeError> {
    let (bytes, cpu, workers) = match output.native.as_ref() {
        Some(NativeActivityResult::Namespace(namespace)) => (
            namespace_preparation_bytes(page_bytes, namespace.page_bytes)
                .ok_or(RuntimeError::Capacity)?,
            1,
            0,
        ),
        Some(_) => (
            PageWriter::working_set_bytes(page_bytes).ok_or(RuntimeError::Capacity)?,
            0,
            0,
        ),
        None if output.analysis.is_some() => (
            page_bytes.checked_mul(6).ok_or(RuntimeError::Capacity)?,
            1,
            1,
        ),
        None => return Ok(None),
    };
    Ok(Some(Resources {
        bytes,
        cpu,
        workers,
        ..Default::default()
    }))
}

fn namespace_preparation_bytes(lineage_page: u64, namespace_page: u64) -> Option<u64> {
    // Validation drops the snapshot before reopening the stored result pages.
    // Lineage construction keeps its writer, input page and encoded facts together.
    let validation = FileNamespaceSnapshot::working_set_bytes(namespace_page)?;
    let lineage = NativeNamespacePages::working_set_bytes(namespace_page)?
        .checked_add(PageWriter::working_set_bytes(lineage_page)?)?
        .checked_add(super::namespace::fact_working_set_bytes(lineage_page)?)?;
    Some(validation.max(lineage))
}

pub fn prepare(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    owner: &RunOwner,
    activity: &ActivityDefinition,
    output: &ActivityOutput,
    policy: &StructureResourcePolicy,
    cancel: &AtomicBool,
) -> LineagePublicationResult<PreparedLineage> {
    if connection.in_transaction()
        || owner.key.case_id != output.proof.source_revision().case_id
        || owner.attempt_id != output.proof.attempt().attempt_id
        || owner.owner_id != output.proof.attempt().owner
    {
        return Err(LineagePublicationError::Binding);
    }
    output.proof.validate()?;
    evidence_core::reader::check_read_control(cancel, policy.deadline_unix_ms)?;
    let binding = binding(owner, activity, output)?;
    let origin = super::origin::from_output(connection, root, output)?;
    let verification = super::origin::verification(output)?;
    let writer = PageWriter::new(binding.clone(), origin, verification, policy, cancel)?;
    let native = SourcePageStorage::open(
        root,
        binding.receipt.generation().source_revision(),
        writer.manifest.origin.scope(),
        output.proof.attempt(),
    )?;
    match output.proof.as_ref() {
        ActivityProof::Range(proof) => native.require_range_inputs(proof.receipt())?,
        ActivityProof::Snapshot(proof) => native.require_snapshot_inputs(proof.receipt())?,
    }
    let mut prepared = LineagePreparation {
        binding,
        native: &native,
        writer,
        snapshot: None,
        deadline_unix_ms: policy.deadline_unix_ms,
    };
    match output.proof.as_ref() {
        ActivityProof::Range(proof) => {
            super::range::prepare(activity, proof.receipt(), &mut prepared)?;
            super::range_trace::prepare(
                connection,
                activity,
                proof.receipt(),
                cancel,
                &mut prepared,
            )?;
        }
        ActivityProof::Snapshot(proof) => {
            if let Some(native) = &output.native {
                super::native::prepare(
                    connection,
                    root,
                    native,
                    proof.receipt(),
                    cancel,
                    &mut prepared,
                )?;
            } else if let Some(analysis) = &output.analysis {
                super::analysis::prepare(connection, root, analysis, cancel, &mut prepared)?;
            } else {
                return Err(LineagePublicationError::Binding);
            }
        }
    }
    let LineagePreparation {
        writer, snapshot, ..
    } = prepared;
    let pages = writer.finish(native)?;
    evidence_core::reader::check_read_control(cancel, policy.deadline_unix_ms)?;
    output.proof.validate()?;
    Ok(PreparedLineage { pages, snapshot })
}

fn binding(
    owner: &RunOwner,
    activity: &ActivityDefinition,
    output: &ActivityOutput,
) -> LineagePublicationResult<LineageBinding> {
    let (receipt, parser_id, parser_version, policy_version) = match output.proof.as_ref() {
        ActivityProof::Range(proof) => {
            let receipt = proof.receipt();
            (
                ReceiptRef::from_verification(receipt)?,
                "native-range-verification".into(),
                receipt.adapter_version.clone(),
                receipt.policy_version.clone(),
            )
        }
        ActivityProof::Snapshot(proof) => {
            let receipt = proof.receipt();
            (
                ReceiptRef::from_snapshot(receipt)?,
                receipt.verifier_id.clone(),
                activity.work.adapter_version.clone(),
                receipt.policy_version.clone(),
            )
        }
    };
    Ok(LineageBinding {
        owner: owner.clone(),
        work_key: activity
            .key()
            .map_err(|_| LineagePublicationError::Binding)?,
        definition_sha256: activity
            .definition_digest()
            .map_err(|_| LineagePublicationError::Binding)?,
        receipt,
        parser_id,
        parser_version,
        policy_version,
    })
}

impl LineagePreparation<'_> {
    pub(super) fn push_fact(&mut self, fact: EncodedLineageFact) -> LineagePublicationResult<()> {
        self.writer.push(self.native, fact)
    }

    pub(super) fn page_rows(&self) -> usize {
        self.writer.manifest.page_rows as usize
    }

    pub(super) fn page_bytes(&self) -> u64 {
        self.writer.manifest.page_bytes
    }

    pub(super) fn deadline_unix_ms(&self) -> Option<u64> {
        self.deadline_unix_ms
    }
}

impl PreparedLineage {
    pub fn checkpoint(&self) -> LineagePublicationResult<super::manifest::LineageCheckpoint> {
        self.pages.identity.checkpoint(super::manifest::PROJECTION)
    }

    pub fn manifest(&self) -> &LineageManifest {
        &self.pages.manifest
    }
}

#[cfg(test)]
#[path = "../../tests/unit/lineage_preparation_budget.rs"]
mod tests;
