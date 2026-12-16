mod activity;
mod bootstrap_activity;
mod cursor;
mod error;
mod event;
mod page_budget;
mod snapshot;
mod target_lineage;

use domain::structure::{RunOwner, TargetResult};
use domain::structure_query::{
    ReceiptRequest, RunEvent, RunInput, RunInputRequest, RunPage, RunPageRequest, RunPageSizing,
    RunRequest, RunSummary, StructureActivity, StructureReceipt, StructureReceiptBody,
    StructureTarget,
};
use persistence_sqlite::repositories::{
    StoredStructureReceipt, StructureReceiptRepo, StructureRunInputRepo, StructureRunRepo,
};
use persistence_sqlite::CaseReadAccess;
use source_kernel::source_db::ActiveCase;

use cursor::QueryKind;
use page_budget::PageState;

pub use error::StructureRunQueryError;

type Result<T> = std::result::Result<T, StructureRunQueryError>;

/// Keep this service for the application session so issued cursors remain available.
#[derive(Default)]
pub struct StructureRunQueryService {
    cursors: cursor::CursorStore,
}

impl StructureRunQueryService {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get_run(&self, active: &ActiveCase, request: &RunRequest) -> Result<RunSummary> {
        request
            .validate()
            .map_err(|_| StructureRunQueryError::InvalidRequest)?;
        let mut connection = snapshot::connection(active, &request.case_id)?;
        connection.with_read_snapshot(|transaction| {
            let summary = snapshot::summary(&transaction, active, request)?;
            Ok(summary)
        })
    }

    pub fn list_targets(
        &self,
        active: &ActiveCase,
        request: &RunPageRequest,
        sizing: RunPageSizing<StructureTarget>,
    ) -> Result<RunPage<StructureTarget>> {
        request
            .validate()
            .map_err(|_| StructureRunQueryError::InvalidRequest)?;
        let mut connection = snapshot::connection(active, &request.case_id)?;
        connection.with_read_snapshot(|transaction| {
            let run = snapshot::require_run(&transaction, active, &request.run_id)?;
            let state = PageState::new(self, active, &run, QueryKind::Targets, request)?;
            let page = state.read(
                self,
                request,
                |page| {
                    StructureRunRepo::new(&transaction).list_targets(
                        run.key(),
                        &state.attempt_id,
                        page,
                    )
                },
                |result| {
                    project_target(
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

    pub fn list_activities(
        &self,
        active: &ActiveCase,
        request: &RunPageRequest,
        sizing: RunPageSizing<StructureActivity>,
    ) -> Result<RunPage<StructureActivity>> {
        request
            .validate()
            .map_err(|_| StructureRunQueryError::InvalidRequest)?;
        let mut connection = snapshot::connection(active, &request.case_id)?;
        connection.with_read_snapshot(|transaction| {
            let run = snapshot::require_run(&transaction, active, &request.run_id)?;
            let state = PageState::new(self, active, &run, QueryKind::Activities, request)?;
            let page = state.read(
                self,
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

    pub fn list_events(
        &self,
        active: &ActiveCase,
        request: &RunPageRequest,
        sizing: RunPageSizing<RunEvent>,
    ) -> Result<RunPage<RunEvent>> {
        request
            .validate()
            .map_err(|_| StructureRunQueryError::InvalidRequest)?;
        let mut connection = snapshot::connection(active, &request.case_id)?;
        connection.with_read_snapshot(|transaction| {
            let run = snapshot::require_run(&transaction, active, &request.run_id)?;
            let state = PageState::new(self, active, &run, QueryKind::Events, request)?;
            let page = state.read(
                self,
                request,
                |page| StructureRunRepo::new(&transaction).list_events(run.key(), page),
                |value| event::project(&request.run_id, value),
                sizing,
            )?;
            Ok(page)
        })
    }

    pub fn get_receipt(
        &self,
        active: &ActiveCase,
        request: &ReceiptRequest,
    ) -> Result<StructureReceipt> {
        request
            .validate()
            .map_err(|_| StructureRunQueryError::InvalidRequest)?;
        let (run_id, attempt_id, receipt_id) = (
            request.run_id.as_str(),
            request.attempt_id.as_str(),
            request.receipt_id.as_str(),
        );
        let mut connection = snapshot::connection(active, &request.case_id)?;
        connection.with_read_snapshot(|transaction| {
            let run = snapshot::require_run(&transaction, active, run_id)?;
            let attempt = StructureRunRepo::new(&transaction)
                .get_attempt(run.key(), attempt_id)?
                .ok_or(StructureRunQueryError::Unavailable)?;
            let receipt = StructureReceiptRepo::new(&transaction)
                .get_for_run(&attempt.owner, receipt_id)?
                .ok_or(StructureRunQueryError::Unavailable)?;
            let result = StructureReceipt {
                case_id: request.case_id.clone(),
                run_id: run_id.into(),
                attempt_id: attempt_id.into(),
                body: match receipt {
                    StoredStructureReceipt::Range(value) => StructureReceiptBody::Range(value),
                    StoredStructureReceipt::Snapshot(value) => {
                        StructureReceiptBody::Snapshot(value)
                    }
                },
            };
            Ok(result)
        })
    }

    pub fn get_input(&self, active: &ActiveCase, request: &RunInputRequest) -> Result<RunInput> {
        request
            .validate()
            .map_err(|_| StructureRunQueryError::InvalidRequest)?;
        let mut connection = snapshot::connection(active, &request.case_id)?;
        connection.with_read_snapshot(|transaction| {
            let run = snapshot::require_run(&transaction, active, &request.run_id)?;
            let attempt = StructureRunRepo::new(&transaction)
                .get_attempt(run.key(), &request.attempt_id)?
                .ok_or(StructureRunQueryError::Unavailable)?;
            let input = StructureRunInputRepo::new(&transaction)
                .find(&attempt.owner, &request.ticket_id)?
                .ok_or(StructureRunQueryError::Unavailable)?;
            let result = RunInput {
                case_id: request.case_id.clone(),
                run_id: attempt.owner.key.run_id,
                attempt_id: attempt.owner.attempt_id,
                ticket_id: input.ticket_id,
                work_key: input.work_key,
                input_subject_id: input.definition.input_subject_id.clone(),
                definition: input.definition,
                result: input.result,
            };
            Ok(result)
        })
    }
}

fn project_target(
    connection: &(impl CaseReadAccess + ?Sized),
    owner: &RunOwner,
    high_water: u64,
    result: TargetResult,
) -> Result<StructureTarget> {
    result
        .validate()
        .map_err(|_| StructureRunQueryError::InvalidStoredRecord)?;
    let lineage = target_lineage::subjects(connection, owner, high_water, &result)?;
    Ok(StructureTarget {
        result,
        lineage_subjects: lineage.targets,
        source_lineage_subjects: lineage.sources,
    })
}
