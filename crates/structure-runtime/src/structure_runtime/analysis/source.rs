use domain::structure::{ConflictReason, SourceRevisionRef, TargetFailure};
use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;

use super::super::{ExecutionContext, RuntimeError};

pub(super) fn validate_generation(
    context: &ExecutionContext<'_>,
    source: &SourceRevisionRef,
    expected: &str,
) -> Result<(), RuntimeError> {
    if super::planning::generation_identity(context.connection, context.case_root, source)?
        != expected
    {
        return Err(RuntimeError::Target(TargetFailure::Conflicted {
            reason: ConflictReason::InputChanged,
        }));
    }
    Ok(())
}

pub(super) fn validate(
    context: &ExecutionContext<'_>,
    source: &SourceRevisionRef,
) -> Result<(), RuntimeError> {
    if source.case_id != context.request.case_id {
        return Err(RuntimeError::InvalidDefinition);
    }
    let capture = context
        .request
        .source_scope
        .iter()
        .find(|capture| capture.source == *source);
    let proof = context
        .input_proofs
        .values()
        .find(|proof| proof.source_revision() == source);
    if capture.is_none() && proof.is_none() {
        return Err(RuntimeError::InvalidDefinition);
    }
    if let Some(proof) = proof {
        proof
            .validate()
            .map_err(super::super::proof_state::classify)?;
    }
    let (current, content) =
        SourceRevisionRepo::new(context.connection).current(&source.case_id, &source.source_id)?;
    if current != *source
        || capture.is_some_and(|capture| capture.acquisition_id != content.acquisition_id)
    {
        return Err(RuntimeError::Target(TargetFailure::Conflicted {
            reason: ConflictReason::InputChanged,
        }));
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../../tests/unit/structure_analysis_source.rs"]
mod tests;
