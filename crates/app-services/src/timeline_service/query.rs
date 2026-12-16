use domain::timeline::query::TimelineRow;
use domain::QueryPage;
use infrastructure::paging::validate_page_offset;
use persistence_source::repositories::timeline_repo::TimelineRepo;
use persistence_source::SourceReadAccess;
use persistence_sqlite::CaseReadAccess;
use std::path::Path;

use super::export::{timeline_event_to_row, timeline_event_to_source_row};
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
    conn: &(impl SourceReadAccess + ?Sized),
    offset: u64,
    limit: u32,
) -> Result<QueryPage<TimelineRow>, TimelineServiceError> {
    query_timeline_filtered(conn, offset, limit, None, None, None)
}

pub fn query_timeline_filtered(
    conn: &(impl SourceReadAccess + ?Sized),
    offset: u64,
    limit: u32,
    time_start: Option<&str>,
    time_end: Option<&str>,
    event_type: Option<&str>,
) -> Result<QueryPage<TimelineRow>, TimelineServiceError> {
    validate_page_offset(offset)
        .map_err(|error| TimelineServiceError::InvalidInput(error.to_string()))?;
    let repo = TimelineRepo::new(conn);
    let total = repo.count_filtered(time_start, time_end, event_type)?;
    let items = repo
        .query_filtered(offset, limit, time_start, time_end, event_type)?
        .into_iter()
        .map(timeline_event_to_row)
        .collect();
    Ok(QueryPage {
        total,
        items,
        next_cursor: None,
    })
}

pub fn count_timeline_events_for_case(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &domain::CaseId,
) -> Result<u64, TimelineServiceError> {
    let mut total = 0u64;
    for (source_id, _) in
        source_db::open_ready_source_connections_read_only(case_conn, case_root, case_id)?
    {
        let source = persistence_source::runtime::open_source_read_only(case_root, &source_id.0)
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

pub fn get_timeline_event_by_id_for_case(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &domain::CaseId,
    reference: &domain::evidence_lineage::EvidenceRef,
) -> Result<Option<TimelineRow>, TimelineServiceError> {
    let (expected, local_id) = timeline_reference(reference, case_id)?;
    let data_source_id = domain::DataSourceId(expected.source_revision().source_id.clone());
    let ready = source_db::open_ready_source_read_only_by_id(
        case_conn,
        case_root,
        case_id,
        &data_source_id,
    )?;
    let fjall = persistence_source::runtime::open_source_read_only(case_root, &data_source_id.0)
        .map_err(TimelineServiceError::from)?;
    let snapshot = fjall.snapshot();
    fjall.require_projection_complete(&snapshot, &data_source_id.0)?;
    fjall.require_timeline_projection_complete(&snapshot, &data_source_id.0)?;
    let revision = fjall.timeline_cursor_revision(&snapshot)?;
    let identity = crate::result_query::ResultReadIdentity::capture_expected(
        case_conn,
        expected,
        fjall.clone(),
        revision,
        "timeline",
    )?;
    let event = fjall
        .timeline_get(&snapshot, &data_source_id.0, local_id)
        .map_err(|error| TimelineServiceError::Other(error.to_string()))?;
    identity.require_current(
        case_conn,
        &persistence_source::control::generation::generation_name(&ready.connection)?,
        fjall.timeline_cursor_revision(&fjall.snapshot())?,
    )?;
    event
        .map(|event| {
            let local_id = event.id.clone();
            let source_object = event.source_object_id.clone();
            let mut row = timeline_event_to_source_row(
                super::fjall::timeline_record_to_domain(event),
                &data_source_id,
            );
            row.evidence_ref = Some(
                domain::evidence_lineage::EvidenceRef::timeline(
                    identity.generation.clone(),
                    domain::TimelineEventId(local_id),
                )
                .map_err(|error| TimelineServiceError::Other(error.to_string()))?,
            );
            row.origin = Some(identity.origin.clone());
            row.source_ref = identity.source_reference(&source_object)?;
            Ok(row)
        })
        .transpose()
}

fn timeline_reference<'reference>(
    reference: &'reference domain::evidence_lineage::EvidenceRef,
    case: &domain::CaseId,
) -> Result<
    (
        &'reference domain::evidence_lineage::GenerationRef,
        &'reference str,
    ),
    TimelineServiceError,
> {
    reference
        .validate()
        .map_err(|error| TimelineServiceError::InvalidInput(error.to_string()))?;
    if reference.kind() != domain::evidence_lineage::EvidenceKind::Timeline {
        return Err(TimelineServiceError::InvalidInput(
            "eventRef must identify a timeline event".into(),
        ));
    }
    let generation = reference.generation().ok_or_else(|| {
        TimelineServiceError::InvalidInput("timeline generation is required".into())
    })?;
    if generation.case_id() != case.0 {
        return Err(persistence_sqlite::DbError::SourceRevisionChanged.into());
    }
    let local = reference.local_id().ok_or_else(|| {
        TimelineServiceError::InvalidInput("timeline local id is required".into())
    })?;
    Ok((generation, local))
}
