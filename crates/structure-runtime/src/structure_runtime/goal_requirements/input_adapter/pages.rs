use domain::structure::{ActivityState, SourceRevisionRef, TargetCoverage};
use persistence_source::analysis_results::{read_analysis_result, AnalysisResultRef};
use persistence_sqlite::repositories::structure_run_repo::{RunCheckpoint, StructureRunRepo};
use std::path::Path;

use super::super::super::{
    analysis_pages::GuestInputPage, BindingContext, BindingDecision, BindingPage, RuntimeError,
    StructureOperation,
};
use super::{definition, output::Payload, InputOperation};

pub(super) fn page(
    operation: &InputOperation,
    context: &BindingContext<'_>,
    ordinal: u32,
) -> Result<BindingPage, RuntimeError> {
    let queries = context.source_queries()?;
    let capture = context
        .source_capture_for_view(&context.changed.capability.view_id)?
        .ok_or(RuntimeError::InvalidDefinition)?;
    let TargetCoverage::Namespace(coverage) = &context.changed.capability.coverage else {
        return Err(RuntimeError::InvalidDefinition);
    };
    let previous = previous_page(context, ordinal, &capture.source)?;
    let (previous_key, cursor, previous_candidates) = match previous {
        Previous::First => (None, None, 0),
        Previous::Ready(key, page) => (
            Some(key),
            page.candidates.next_cursor,
            page.previous_candidates + page.candidates.entries.len() as u64,
        ),
        Previous::Waiting => {
            return Ok(BindingPage {
                decision: BindingDecision::Deferred,
                next_position: None,
            })
        }
        Previous::Finished => {
            return Ok(BindingPage {
                decision: BindingDecision::NotMatched,
                next_position: None,
            })
        }
    };
    let candidates = super::super::super::analysis::file_inputs::page(
        queries.connection,
        queries.case_root,
        context.request,
        queries.cancel,
        capture,
        &context.changed.scope_id,
        &coverage.context,
        cursor.as_deref(),
    )?;
    let next_position = candidates.next_cursor.as_ref().map(|_| ordinal + 1);
    let definition = definition::build(
        operation.descriptor(),
        context.changed,
        capture,
        &context.request.analysis_profiles,
        previous_key,
        Some(GuestInputPage {
            ordinal,
            input_cursor: cursor,
            previous_candidates,
            candidates,
        }),
    )?;
    super::super::super::analysis::validate_output_budget(
        &serde_json::to_value(&definition).map_err(|_| RuntimeError::InvalidDefinition)?,
        context
            .request
            .resource_policy
            .page_bytes
            .min(persistence_sqlite::repositories::structure_run_repo::MAX_RECORD_BYTES as u64),
    )?;
    Ok(BindingPage {
        decision: BindingDecision::Bound(vec![definition]),
        next_position,
    })
}

enum Previous {
    First,
    Ready(String, GuestInputPage),
    Waiting,
    Finished,
}

fn previous_page(
    context: &BindingContext<'_>,
    ordinal: u32,
    source: &SourceRevisionRef,
) -> Result<Previous, RuntimeError> {
    if ordinal == 0 {
        return Ok(Previous::First);
    }
    let queries = context.source_queries()?;
    let repository = StructureRunRepo::new(queries.connection);
    let key = repository
        .analysis_input_work(queries.owner, ordinal - 1, &context.changed.capability.id)?
        .ok_or(RuntimeError::MissingDependency)?;
    let stored = repository
        .get_activity(&queries.owner.key, &queries.owner.attempt_id, &key)?
        .ok_or(RuntimeError::MissingDependency)?;
    let activity = stored.registration.activity;
    if !activity.state.is_terminal() {
        return Ok(Previous::Waiting);
    }
    if activity.state != ActivityState::Succeeded {
        return Ok(Previous::Finished);
    }
    let receipt = activity.output_receipt.ok_or(RuntimeError::InvalidOutput)?;
    let checkpoint = repository
        .get_checkpoint(
            &queries.owner.key,
            &queries.owner.attempt_id,
            &key,
            &receipt,
        )?
        .ok_or(RuntimeError::InvalidOutput)?;
    let output = read_page(queries.case_root, source, &checkpoint)?;
    let page = output.guest_page.ok_or(RuntimeError::InvalidOutput)?;
    if page.candidates.next_cursor.is_none() {
        return Ok(Previous::Finished);
    }
    Ok(Previous::Ready(key, page))
}

pub(in crate::structure_runtime) fn read_page(
    root: &Path,
    source: &SourceRevisionRef,
    checkpoint: &RunCheckpoint,
) -> Result<Payload, RuntimeError> {
    let reference: AnalysisResultRef =
        serde_json::from_value(checkpoint.payload["reference"].clone())
            .map_err(|_| RuntimeError::InvalidOutput)?;
    let stored = read_analysis_result(root, source, &checkpoint.checkpoint_id)?;
    if stored.reference != reference
        || stored.receipt.id != checkpoint.checkpoint_id
        || checkpoint.payload["analysisProfile"] != super::ADAPTER
    {
        return Err(RuntimeError::InvalidOutput);
    }
    serde_json::from_value(stored.output).map_err(|_| RuntimeError::InvalidOutput)
}
