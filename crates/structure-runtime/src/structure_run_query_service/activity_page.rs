use super::{
    activity, cursor::QueryKind, page_budget::PageState, snapshot, Result,
    StructureRunQueryError as Error, StructureRunQueryService,
};
use domain::structure_query::{RunPage, RunPageRequest, RunPageSizing, StructureActivity};
use persistence_sqlite::repositories::structure_run_repo::StructureRunRepo;
use source_kernel::active_case::ActiveCase;

pub(super) fn list(
    service: &StructureRunQueryService,
    active: &ActiveCase,
    request: &RunPageRequest,
    sizing: RunPageSizing<StructureActivity>,
) -> Result<RunPage<StructureActivity>> {
    request.validate().map_err(|_| Error::InvalidRequest)?;
    let mut connection = snapshot::connection(active, &request.case_id)?;
    connection.with_read_snapshot(|transaction| {
        let run = snapshot::require_run(&transaction, active, &request.run_id)?;
        let state = PageState::new(service, active, &run, QueryKind::Activities, request)?;
        let page = state.read(
            service,
            request,
            |page| {
                StructureRunRepo::new(&transaction).list_activities(
                    run.key(),
                    &state.attempt_id,
                    page,
                )
            },
            |value| {
                activity::project(
                    &transaction,
                    &run.registration.owner,
                    state.high_water,
                    value,
                )
            },
            sizing,
        )?;
        Ok(page)
    })
}
