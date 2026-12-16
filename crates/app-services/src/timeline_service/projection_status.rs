//! Read-side case-wide timeline projection status enumeration.
//!
//! Every data source of the case is listed. Storage failures remain errors.
//! Missing projection markers are reported as unready. The overall state is
//! the worst per-source state (deferred > building > complete).

use domain::timeline::query::{
    TimelineProjectionSourceStatus, TimelineProjectionState, TimelineProjectionStatus,
};
use domain::{CaseId, DataSourceId};
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use persistence_sqlite::CaseReadAccess;
use std::path::Path;

use super::TimelineServiceError;

pub fn get_timeline_projection_status(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
) -> Result<TimelineProjectionStatus, TimelineServiceError> {
    let repo = DataSourceRepo::new(case_conn);
    let mut sources = Vec::new();
    let mut overall = TimelineProjectionState::Complete;
    for source in repo.find_by_case(case_id)? {
        let row = read_source_status(case_root, &source.id)?;
        overall = worst_state(overall, row.state);
        sources.push(row);
    }
    Ok(TimelineProjectionStatus {
        state: overall,
        sources,
    })
}

pub(crate) fn read_source_status(
    case_root: &Path,
    source_id: &DataSourceId,
) -> Result<TimelineProjectionSourceStatus, TimelineServiceError> {
    let handle = persistence_source::runtime::open_source_read_only(case_root, &source_id.0)?;
    let snapshot = handle.snapshot();
    let Some(payload) = handle.timeline_projection_state(&snapshot, &source_id.0)? else {
        return Ok(TimelineProjectionSourceStatus {
            data_source_id: source_id.0.clone(),
            state: TimelineProjectionState::Deferred,
            identity: None,
            inserted_events: 0,
            required_bytes: None,
            available_bytes: None,
            reason: Some("timeline projection state is missing".into()),
            updated_at: None,
        });
    };
    Ok(TimelineProjectionSourceStatus {
        data_source_id: source_id.0.clone(),
        state: map_state(payload.status),
        identity: Some(payload.identity),
        inserted_events: payload.inserted_events,
        required_bytes: Some(payload.required_bytes),
        available_bytes: Some(payload.available_bytes),
        reason: payload.reason,
        updated_at: Some(payload.updated_at),
    })
}

fn map_state(state: persistence_source::store::TimelineProjectionState) -> TimelineProjectionState {
    match state {
        persistence_source::store::TimelineProjectionState::Complete => {
            TimelineProjectionState::Complete
        }
        persistence_source::store::TimelineProjectionState::Building => {
            TimelineProjectionState::Building
        }
        persistence_source::store::TimelineProjectionState::Deferred => {
            TimelineProjectionState::Deferred
        }
    }
}

fn worst_state(
    left: TimelineProjectionState,
    right: TimelineProjectionState,
) -> TimelineProjectionState {
    let rank = |state: TimelineProjectionState| match state {
        TimelineProjectionState::Deferred => 2,
        TimelineProjectionState::Building => 1,
        TimelineProjectionState::Complete => 0,
    };
    if rank(left) >= rank(right) {
        left
    } else {
        right
    }
}
