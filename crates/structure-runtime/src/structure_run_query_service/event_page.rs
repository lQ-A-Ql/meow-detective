use super::{
    cursor::QueryKind, event, page_budget::PageState, snapshot, Result,
    StructureRunQueryError as Error, StructureRunQueryService,
};
use domain::structure_query::{RunEvent, RunPage, RunPageRequest, RunPageSizing};
use persistence_sqlite::repositories::structure_run_repo::StructureRunRepo;
use source_kernel::active_case::ActiveCase;

pub(super) fn list(
    service: &StructureRunQueryService,
    active: &ActiveCase,
    request: &RunPageRequest,
    sizing: RunPageSizing<RunEvent>,
) -> Result<RunPage<RunEvent>> {
    request.validate().map_err(|_| Error::InvalidRequest)?;
    let mut connection = snapshot::connection(active, &request.case_id)?;
    connection.with_read_snapshot(|transaction| {
        let run = snapshot::require_run(&transaction, active, &request.run_id)?;
        let state = PageState::new(service, active, &run, QueryKind::Events, request)?;
        let page = state.read(
            service,
            request,
            |page| StructureRunRepo::new(&transaction).list_events(run.key(), page),
            |value| event::project(&request.run_id, value),
            sizing,
        )?;
        Ok(page)
    })
}
