use std::path::Path;

use domain::{
    structure::RunState,
    structure_query::{CancelRunRequest, RunSummary},
    CaseId,
};
use persistence_sqlite::repositories::RunRecord;
use persistence_sqlite::repositories::StructureRunRepo;
use source_kernel::source_db::ActiveCase;
use structure_runtime::runs::{StructureRunControlError, StructureRunControlService};

use super::{lifecycle, ExecutableCapability, PostImportError, PostImportRuntime};

impl PostImportRuntime {
    pub fn cancel_structure_run(
        &self,
        service: &StructureRunControlService,
        active: &ActiveCase,
        request: &CancelRunRequest,
    ) -> Result<RunSummary, StructureRunControlError> {
        service.cancel_with_capability_resolver(active, request, |connection, run| {
            if StructureRunRepo::new(connection).is_source_processing_run(run.key())? {
                return Ok(lifecycle::capabilities(self, &active.case_root, run)
                    .map_err(std::io::Error::other)?);
            }
            Ok(self.capabilities.clone())
        })
    }
}

pub(super) fn cancel(
    runtime: &PostImportRuntime,
    case: &CaseId,
    root: &Path,
    source: &str,
    kind: ExecutableCapability,
) -> Result<bool, PostImportError> {
    let connection = source_kernel::source_db::open_existing_case_db(
        &source_kernel::source_db::case_db_path(root),
    )?;
    let Some(run) = StructureRunRepo::new(&connection).find_processing_run(
        &case.0,
        source,
        kind.selection().profile_id(),
        true,
    )?
    else {
        return Ok(false);
    };
    cancel_run(runtime, root, &run)
}

pub(super) fn cancel_run(
    runtime: &PostImportRuntime,
    root: &Path,
    run: &RunRecord,
) -> Result<bool, PostImportError> {
    let mut connection = source_kernel::source_db::open_existing_case_db(
        &source_kernel::source_db::case_db_path(root),
    )?;
    let runs = StructureRunRepo::new(&connection);
    let current = runs.get(run.key())?.ok_or(PostImportError::Interrupted)?;
    if current.registration.owner != run.registration.owner
        || !matches!(current.state, RunState::Queued | RunState::Running)
    {
        return Ok(false);
    }
    let capabilities = lifecycle::capabilities(runtime, root, &current)?;
    Ok(structure_runtime::runs::cancel_owned_run(
        &runtime.tasks,
        &mut connection,
        root,
        &current.registration.owner,
        capabilities.as_ref(),
    )?)
}
