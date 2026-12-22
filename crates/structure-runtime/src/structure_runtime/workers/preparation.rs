use super::{ActivityWorkItem, PreparedCompletion, WorkerContext};
use crate::structure_runtime::{ActivityOutput, RuntimeError};
use source_kernel::resources::{current_pool, Resources, MIB};

pub(super) fn prepare<P>(
    context: &WorkerContext<'_>,
    item: &ActivityWorkItem<P>,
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
    let preparation = if output.analysis.is_some() {
        let page_bytes = context.request.resource_policy.page_bytes;
        let bytes = page_bytes
            .checked_mul(6)
            .and_then(|bytes| bytes.checked_add(8 * MIB))
            .ok_or(RuntimeError::Capacity)?;
        Some(
            current_pool()
                .workspace_for(
                    Resources {
                        bytes,
                        cpu: 1,
                        workers: 1,
                        ..Default::default()
                    },
                    cancel,
                )
                .map_err(|error| super::super::proof_state::classify(error.into_io()))?,
        )
    } else {
        None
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
