use super::{ActivityWorkItem, PreparedCompletion, WorkerContext};
use crate::structure_runtime::{ActivityOutput, RuntimeError};
use source_kernel::resources::current_pool;

pub(super) fn prepare<P>(
    context: &WorkerContext<'_>,
    item: &mut ActivityWorkItem<P>,
    output: &ActivityOutput,
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
) -> Result<PreparedCompletion, RuntimeError> {
    super::super::completion_fence::require_owner(context.owner, &context.request.case_id, output)?;
    let _scope = item.resource_pool.as_ref().map_or_else(
        || context.resources.enter(),
        source_kernel::resources::ResourcePool::enter,
    );
    output.validate_binding(&item.definition)?;
    let cancel = item.cancel.as_ref().unwrap_or(context.cancel);
    let preparation = match item.preparation_workspace.take() {
        Some(workspace) => Some(workspace),
        None => crate::evidence_lineage::worker_resources(
            output,
            context.request.resource_policy.page_bytes,
        )?
        .map(|resources| {
            // Completed payloads stay pinned. Never hold a worker while waiting
            // for another completion or publication to release capacity.
            current_pool()
                .try_workspace_alongside_live(resources, cancel)
                .map_err(|error| super::super::proof_state::classify(error.into_io()))
        })
        .transpose()?,
    };
    let _preparation_scope = preparation
        .as_ref()
        .map(|workspace| workspace.pool().enter());
    if let Some(native) = &output.native {
        native.validate_stored(connection, context.case_root, cancel)?;
    }
    if let Some(analysis) = &output.analysis {
        let stored = persistence_source::analysis_results::read_analysis_result(
            context.case_root,
            &analysis.source_revision,
            &analysis.receipt.id,
        )?;
        if stored.receipt != analysis.receipt
            || stored.reference != analysis.storage
            || stored.output != analysis.details
        {
            return Err(RuntimeError::InvalidOutput);
        }
    }
    let checkpoint =
        crate::structure_runtime::stored_output::prepare(connection, context.case_root, output)?;
    let lineage = crate::postprocess_timing::measure("lineagePrepare", || {
        crate::structure_runtime::lineage_completion::prepare_output(
            connection,
            context.case_root,
            context.owner,
            &item.definition,
            output,
            &context.request.resource_policy,
            cancel,
        )
    })?;
    Ok(PreparedCompletion {
        checkpoint,
        lineage,
    })
}
