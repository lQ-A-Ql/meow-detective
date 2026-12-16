use super::{
    cursor::QueryKind, page_budget::PageState, snapshot, target, Result,
    StructureRunQueryError as Error, StructureRunQueryService,
};
use domain::structure_query::{RunPage, RunPageRequest, RunPageSizing, StructureTarget};
use persistence_sqlite::repositories::structure_run_repo::StructureRunRepo;
use source_kernel::active_case::ActiveCase;

pub(super) fn list(
    service: &StructureRunQueryService,
    active: &ActiveCase,
    request: &RunPageRequest,
    sizing: RunPageSizing<StructureTarget>,
) -> Result<RunPage<StructureTarget>> {
    request.validate().map_err(|_| Error::InvalidRequest)?;
    let mut connection = snapshot::connection(active, &request.case_id)?;
    connection.with_read_snapshot(|transaction| {
        let run = snapshot::require_run(&transaction, active, &request.run_id)?;
        let state = PageState::new(service, active, &run, QueryKind::Targets, request)?;
        let page = state.read(
            service,
            request,
            |page| {
                StructureRunRepo::new(&transaction).list_targets(run.key(), &state.attempt_id, page)
            },
            |result| {
                target::project(
                    &transaction,
                    &run.registration.owner,
                    state.high_water,
                    result,
                )
            },
            sizing,
        )?;
        Ok(page)
    })
}
