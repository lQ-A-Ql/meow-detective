use persistence_sqlite::repositories::structure_run_repo::StructureRunRepo;
use source_kernel::active_case::ActiveCase;
use transport::dto::{
    StructureActivityPageDto, StructureRunEventPageDto, StructureRunPageRequestDto,
    StructureRunRequestDto, StructureRunSummaryDto, StructureTargetPageDto,
};

use super::{
    cursor::QueryKind,
    mapping,
    pagination::{self, PageState},
    snapshot, Result, StructureRunQueryError, StructureRunQueryService,
};

pub(super) fn get_run(
    active: &ActiveCase,
    request: &StructureRunRequestDto,
) -> Result<StructureRunSummaryDto> {
    request
        .validate()
        .map_err(|_| StructureRunQueryError::InvalidRequest)?;
    let connection = active
        .connection()
        .map_err(|_| StructureRunQueryError::SessionUnavailable)?;
    let transaction = snapshot::transaction(&connection)?;
    let summary = snapshot::summary(&transaction, active, request)?;
    transaction.commit()?;
    Ok(summary)
}

pub(super) fn list_targets(
    service: &StructureRunQueryService,
    active: &ActiveCase,
    request: &StructureRunPageRequestDto,
) -> Result<StructureTargetPageDto> {
    request
        .validate()
        .map_err(|_| StructureRunQueryError::InvalidRequest)?;
    let connection = active
        .connection()
        .map_err(|_| StructureRunQueryError::SessionUnavailable)?;
    let transaction = snapshot::transaction(&connection)?;
    let run = snapshot::require_run(&transaction, active, &request.run_id)?;
    let state = PageState::new(service, active, &run, QueryKind::Targets, request)?;
    let repo = StructureRunRepo::new(&transaction);
    let page = pagination::read(
        &state,
        request,
        |page| repo.list_targets(run.key(), &state.attempt_id, page),
        |result| {
            mapping::target(
                &transaction,
                &run.registration.owner,
                state.high_water,
                result,
            )
        },
    )?;
    transaction.commit()?;
    let result = StructureTargetPageDto {
        run_id: state.run_id.clone(),
        attempt_id: state.attempt_id.clone(),
        query_version: state.query_version.clone(),
        event_sequence: state.high_water.to_string(),
        next_cursor: state.issue(service, &page)?,
        entries: page.entries,
    };
    result
        .validate()
        .map_err(|_| StructureRunQueryError::InvalidStoredRecord)?;
    Ok(result)
}

pub(super) fn list_activities(
    service: &StructureRunQueryService,
    active: &ActiveCase,
    request: &StructureRunPageRequestDto,
) -> Result<StructureActivityPageDto> {
    request
        .validate()
        .map_err(|_| StructureRunQueryError::InvalidRequest)?;
    let connection = active
        .connection()
        .map_err(|_| StructureRunQueryError::SessionUnavailable)?;
    let transaction = snapshot::transaction(&connection)?;
    let run = snapshot::require_run(&transaction, active, &request.run_id)?;
    let state = PageState::new(service, active, &run, QueryKind::Activities, request)?;
    let repo = StructureRunRepo::new(&transaction);
    let page = pagination::read(
        &state,
        request,
        |page| repo.list_activities(run.key(), &state.attempt_id, page),
        |activity| {
            mapping::activity(
                &transaction,
                &run.registration.owner,
                state.high_water,
                activity,
            )
        },
    )?;
    transaction.commit()?;
    let result = StructureActivityPageDto {
        run_id: state.run_id.clone(),
        attempt_id: state.attempt_id.clone(),
        query_version: state.query_version.clone(),
        event_sequence: state.high_water.to_string(),
        next_cursor: state.issue(service, &page)?,
        entries: page.entries,
    };
    result
        .validate()
        .map_err(|_| StructureRunQueryError::InvalidStoredRecord)?;
    Ok(result)
}

pub(super) fn list_events(
    service: &StructureRunQueryService,
    active: &ActiveCase,
    request: &StructureRunPageRequestDto,
) -> Result<StructureRunEventPageDto> {
    request
        .validate()
        .map_err(|_| StructureRunQueryError::InvalidRequest)?;
    let connection = active
        .connection()
        .map_err(|_| StructureRunQueryError::SessionUnavailable)?;
    let transaction = snapshot::transaction(&connection)?;
    let run = snapshot::require_run(&transaction, active, &request.run_id)?;
    let state = PageState::new(service, active, &run, QueryKind::Events, request)?;
    let repo = StructureRunRepo::new(&transaction);
    let page = pagination::read(
        &state,
        request,
        |page| repo.list_events(run.key(), page),
        |event| mapping::event(&state.run_id, event),
    )?;
    transaction.commit()?;
    let next_cursor = state.issue(service, &page)?;
    let result = StructureRunEventPageDto {
        run_id: state.run_id,
        attempt_id: state.attempt_id,
        query_version: state.query_version,
        event_sequence: state.high_water.to_string(),
        entries: page.entries,
        next_cursor,
    };
    result
        .validate()
        .map_err(|_| StructureRunQueryError::InvalidStoredRecord)?;
    Ok(result)
}
