use persistence_source::repositories::timeline_repo::TimelineRepo;
use rusqlite::Connection;
use std::path::Path;
use transport::{
    dto::TimelineEventDto,
    paging::{validate_page_offset, PageResponse},
};

use super::export::{timeline_event_to_dto, timeline_event_to_source_dto};
use super::TimelineServiceError;
use source_kernel::source_db;

#[derive(Debug, Clone, Copy, Default)]
pub struct TimelineQuery<'a> {
    pub offset: u64,
    pub limit: u32,
    pub time_start: Option<&'a str>,
    pub time_end: Option<&'a str>,
    pub event_type: Option<&'a str>,
    pub cursor: Option<&'a str>,
}

impl TimelineQuery<'_> {
    pub const fn unfiltered(offset: u64, limit: u32) -> Self {
        Self {
            offset,
            limit,
            time_start: None,
            time_end: None,
            event_type: None,
            cursor: None,
        }
    }
}

pub fn query_timeline(
    conn: &Connection,
    offset: u64,
    limit: u32,
) -> Result<PageResponse<TimelineEventDto>, TimelineServiceError> {
    query_timeline_filtered(conn, offset, limit, None, None, None)
}

pub fn query_timeline_filtered(
    conn: &Connection,
    offset: u64,
    limit: u32,
    time_start: Option<&str>,
    time_end: Option<&str>,
    event_type: Option<&str>,
) -> Result<PageResponse<TimelineEventDto>, TimelineServiceError> {
    validate_page_offset(offset)
        .map_err(|error| TimelineServiceError::InvalidInput(error.to_string()))?;
    let repo = TimelineRepo::new(conn);
    let total = repo.count_filtered(time_start, time_end, event_type)?;
    let items = repo
        .query_filtered(offset, limit, time_start, time_end, event_type)?
        .into_iter()
        .map(timeline_event_to_dto)
        .collect();
    Ok(PageResponse {
        total,
        items,
        next_cursor: None,
    })
}

pub fn count_timeline_events_for_case(
    case_conn: &Connection,
    case_root: &Path,
    case_id: &domain::CaseId,
) -> Result<u64, TimelineServiceError> {
    let mut total = 0u64;
    for (source_id, _) in
        source_db::open_ready_source_connections_read_only(case_conn, case_root, case_id)?
    {
        let source = source_db::open_registered_fjall_source_read_only(case_root, &source_id)
            .map_err(TimelineServiceError::from)?;
        let snapshot = source.snapshot();
        source.require_projection_complete(&snapshot, &source_id.0)?;
        if let Err(error) = source.require_timeline_projection_complete(&snapshot, &source_id.0) {
            super::gate::skip_if_not_ready(error, &source_id.0)?;
            continue;
        }
        total = total.saturating_add(source.timeline_count_by_time(
            &snapshot,
            &source_id.0,
            None,
            None,
        )?);
    }
    Ok(total)
}

pub fn get_timeline_event_by_id(
    conn: &Connection,
    event_id: &str,
) -> Result<Option<TimelineEventDto>, TimelineServiceError> {
    Ok(TimelineRepo::new(conn)
        .find_by_id(event_id)?
        .map(timeline_event_to_dto))
}

pub fn get_timeline_event_by_id_for_case(
    case_conn: &Connection,
    case_root: &Path,
    case_id: &domain::CaseId,
    event_id: &str,
) -> Result<Option<TimelineEventDto>, TimelineServiceError> {
    let (data_source_id, local_id) =
        source_db::parse_source_scoped_id("Timeline event id", event_id).map_err(|error| {
            TimelineServiceError::InvalidInput(format!(
                "{error}; source database timeline events require ds:<dataSourceId>:<localId>"
            ))
        })?;
    source_db::open_ready_source_read_only_by_id(case_conn, case_root, case_id, &data_source_id)?;
    let fjall = source_db::open_registered_fjall_source_read_only(case_root, &data_source_id)
        .map_err(TimelineServiceError::from)?;
    let snapshot = fjall.snapshot();
    fjall.require_projection_complete(&snapshot, &data_source_id.0)?;
    fjall.require_timeline_projection_complete(&snapshot, &data_source_id.0)?;
    Ok(fjall
        .timeline_get(&snapshot, &data_source_id.0, &local_id)
        .map_err(|error| TimelineServiceError::Other(error.to_string()))?
        .map(|event| {
            timeline_event_to_source_dto(
                super::fjall::timeline_record_to_domain(event),
                &data_source_id,
            )
        }))
}
