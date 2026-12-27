use std::collections::{BTreeMap, BTreeSet};

use domain::structure::{
    BootstrapActivityDefinition, SourceCaptureRef, StructureBootstrapResult,
    StructureBootstrapSourceKind, StructureSubmission,
};
use persistence_sqlite::{CaseReadAccess, CaseWriteSession};
use source_kernel::resources::{current_pool, ResourceError, Resources, Workspace};

use super::{begin_input, execute_input, persist_result};
use crate::structure_intake_service::StructureIntakeServiceError;
use crate::structure_run_service::{StructureRunExecution, StructureRunServiceError, ValidatedRun};

type InputResult = Result<StructureBootstrapResult, StructureRunServiceError>;

struct Input<'a> {
    definition: &'a BootstrapActivityDefinition,
    consumers: &'a BTreeSet<String>,
}

pub(super) fn capture_inputs(
    execution: &mut StructureRunExecution<'_>,
    run: &ValidatedRun,
    consumers: &BTreeMap<String, BTreeSet<String>>,
    definitions: &[BootstrapActivityDefinition],
    captures: &mut Vec<SourceCaptureRef>,
) -> Result<(), StructureRunServiceError> {
    let input = |definition: &BootstrapActivityDefinition| {
        consumers
            .get(&definition.bootstrap.input.source_id)
            .ok_or(StructureRunServiceError::InvalidRequest)
    };
    let mut remaining = definitions;
    while let Some((first, rest)) = remaining.split_first() {
        let first = Input {
            definition: first,
            consumers: input(first)?,
        };
        if let Some((second, tail)) = rest.split_first() {
            if let Some(slots) = reserve_pair(execution, &run.submission, first.definition, second)
            {
                let second = Input {
                    definition: second,
                    consumers: input(second)?,
                };
                let results = execute_pair(execution, run, &first, &second, slots)?;
                for (item, outcome) in [first, second].into_iter().zip(results) {
                    // A growing reader can exceed its initial reservation. Once both
                    // workspaces have drained, admit that pending ticket on its own.
                    let result = match outcome {
                        Err(StructureRunServiceError::Bootstrap(
                            StructureIntakeServiceError::Resource(ResourceError::Busy),
                        )) => execute_input(execution, item.definition, run, item.consumers)?,
                        other => other?,
                    };
                    save(execution, &item, result, captures)?;
                }
                remaining = tail;
                continue;
            }
        }
        begin_input(execution, first.definition)?;
        let result = execute_input(execution, first.definition, run, first.consumers)?;
        save(execution, &first, result, captures)?;
        remaining = rest;
    }
    Ok(())
}

fn save(
    execution: &mut StructureRunExecution<'_>,
    item: &Input<'_>,
    result: StructureBootstrapResult,
    captures: &mut Vec<SourceCaptureRef>,
) -> Result<(), StructureRunServiceError> {
    persist_result(execution, item.definition, &result)?;
    if let Some(capture) = result.capture() {
        captures.push(capture.clone());
    }
    Ok(())
}

fn reserve_pair(
    execution: &StructureRunExecution<'_>,
    submission: &StructureSubmission,
    left: &BootstrapActivityDefinition,
    right: &BootstrapActivityDefinition,
) -> Option<[Workspace; 2]> {
    let options = submission.import_options.as_ref()?;
    let policy = &submission.resource_policy;
    if options.max_import_workers == Some(1)
        || policy.active_work_items < 2
        || left.bootstrap.input.source_id == right.bootstrap.input.source_id
        || ![left, right].iter().all(|input| {
            matches!(
                input.bootstrap.source_kind,
                StructureBootstrapSourceKind::RawFile | StructureBootstrapSourceKind::E01File
            )
        })
    {
        return None;
    }
    let pool = current_pool();
    let floor = Resources {
        cpu: 1,
        workers: 1,
        readers: 1,
        handles: 3,
        io_domains: 1,
        bytes: policy.page_bytes,
        ..Default::default()
    };
    Some([
        pool.try_workspace(floor, execution.cancel).ok()?,
        pool.try_workspace(floor, execution.cancel).ok()?,
    ])
}

fn execute_pair(
    execution: &mut StructureRunExecution<'_>,
    run: &ValidatedRun,
    first: &Input<'_>,
    second: &Input<'_>,
    [left, right]: [Workspace; 2],
) -> Result<[InputResult; 2], StructureRunServiceError> {
    let database = execution
        .connection
        .database_path()
        .ok_or(StructureRunServiceError::InvalidRequest)?;
    let mut writer = CaseWriteSession::open_existing(&database)?;
    begin_input(execution, first.definition)?;
    begin_input(execution, second.definition)?;
    let mut sibling = StructureRunExecution {
        connection: &mut writer,
        case_root: execution.case_root,
        active_case_id: execution.active_case_id,
        owner: execution.owner,
        cancel: execution.cancel,
        capabilities: execution.capabilities,
    };
    std::thread::scope(|scope| {
        let handle = std::thread::Builder::new()
            .name("image-intake".into())
            .spawn_scoped(scope, move || {
                let _scope = right.pool().enter();
                execute_input(&mut sibling, second.definition, run, second.consumers)
            })?;
        let _scope = left.pool().enter();
        let first = execute_input(execution, first.definition, run, first.consumers);
        let second = handle
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
        Ok([first, second])
    })
}
