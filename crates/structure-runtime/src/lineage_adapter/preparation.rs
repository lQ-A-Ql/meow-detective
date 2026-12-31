use std::{path::Path, sync::atomic::AtomicBool};

use domain::evidence_lineage::ReceiptRef;
use domain::structure::{RunOwner, StructureResourcePolicy};
pub(super) use evidence_lineage::LineagePreparation;

use crate::structure_runtime::{
    native_catalog::NativeNamespacePages, ActivityDefinition, ActivityOutput, ActivityProof,
    NativeActivityResult, RuntimeError,
};
use source_kernel::{resources::Resources, source_runtime::FileNamespaceSnapshot};

use super::{LineageBinding, LineagePublicationError, LineagePublicationResult, PreparedLineage};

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
            LineagePreparation::working_set_bytes(page_bytes).ok_or(RuntimeError::Capacity)?,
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
        .checked_add(LineagePreparation::working_set_bytes(lineage_page)?)?
        .checked_add(super::namespace::fact_working_set_bytes(lineage_page)?)?;
    Some(validation.max(lineage))
}

pub(crate) fn prepare(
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
    let prepared = LineagePreparation::build(
        root,
        binding,
        origin,
        verification,
        policy,
        cancel,
        |prepared| match output.proof.as_ref() {
            ActivityProof::Range(proof) => {
                prepared.range(connection, &activity.subject, proof.receipt(), cancel)
            }
            ActivityProof::Snapshot(proof) => {
                prepared.require_snapshot_inputs(proof.receipt())?;
                if let Some(native) = &output.native {
                    super::native::prepare(
                        connection,
                        root,
                        native,
                        proof.receipt(),
                        cancel,
                        prepared,
                    )
                } else if let Some(analysis) = &output.analysis {
                    super::analysis::prepare(connection, root, analysis, cancel, prepared)
                } else {
                    Err(LineagePublicationError::Binding)
                }
            }
        },
    )?;
    output.proof.validate()?;
    Ok(prepared)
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
        definition_blake3: activity
            .definition_digest()
            .map_err(|_| LineagePublicationError::Binding)?,
        receipt,
        parser_id,
        parser_version,
        policy_version,
    })
}

#[cfg(test)]
#[path = "../../tests/unit/lineage_preparation_budget.rs"]
mod tests;
