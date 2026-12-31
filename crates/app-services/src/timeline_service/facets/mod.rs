mod histogram;
mod native;
mod source;

use chrono::{DateTime, Utc};
use domain::timeline::query::{TimelineFacetCount, TimelineFacetRequest, TimelineFacets};
use persistence_sqlite::CaseReadAccess;
use std::{collections::BTreeMap, path::Path};

use super::TimelineServiceError;

pub fn get_timeline_facets_for_case(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &domain::CaseId,
    request: &TimelineFacetRequest,
) -> Result<TimelineFacets, TimelineServiceError> {
    let time_start = parse_boundary("timeStart", request.time_start.as_deref())?;
    let time_end = parse_boundary("timeEnd", request.time_end.as_deref())?;
    if let (Some(start), Some(end)) = (time_start, time_end) {
        if start > end {
            return Err(TimelineServiceError::InvalidInput(
                "timeStart must be before or equal to timeEnd".to_string(),
            ));
        }
    }

    let ready_source_ids =
        super::sources::source_ids(case_conn, case_root, case_id, request.batch_id.as_deref())?;
    native::get(
        case_root,
        &ready_source_ids,
        time_start,
        time_end,
        request.event_type.as_deref(),
        request.bucket_count,
    )
}

fn parse_boundary(label: &str, value: Option<&str>) -> Result<Option<i64>, TimelineServiceError> {
    value
        .map(|value| {
            DateTime::parse_from_rfc3339(value)
                .map(|timestamp| timestamp.timestamp())
                .map_err(|_| {
                    TimelineServiceError::InvalidInput(format!(
                        "{label} must be an RFC3339 timestamp"
                    ))
                })
        })
        .transpose()
}

/// Converts one validated epoch-second boundary into a facet window edge.
fn epoch_to_datetime(
    label: &str,
    epoch: Option<i64>,
) -> Result<Option<DateTime<Utc>>, TimelineServiceError> {
    epoch
        .map(|value| {
            DateTime::<Utc>::from_timestamp(value, 0).ok_or_else(|| {
                TimelineServiceError::InvalidInput(format!(
                    "{label} must be a representable timeline timestamp"
                ))
            })
        })
        .transpose()
}

fn format_epoch(epoch: i64) -> Result<String, TimelineServiceError> {
    DateTime::<Utc>::from_timestamp(epoch, 0)
        .map(|timestamp| timestamp.to_rfc3339())
        .ok_or_else(|| {
            TimelineServiceError::Other("timeline timestamp is out of range".to_string())
        })
}

fn empty_facets(event_types: BTreeMap<String, u64>) -> TimelineFacets {
    TimelineFacets {
        total_events: 0,
        start_ts: None,
        end_ts: None,
        event_types: facet_counts(event_types),
        data_sources: Vec::new(),
        histogram: Vec::new(),
    }
}

fn facet_counts(event_types: BTreeMap<String, u64>) -> Vec<TimelineFacetCount> {
    event_types
        .into_iter()
        .map(|(value, count)| TimelineFacetCount { value, count })
        .collect()
}
