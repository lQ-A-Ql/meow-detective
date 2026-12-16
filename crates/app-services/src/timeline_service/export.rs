use domain::import::PerformanceReport;
use domain::timeline::query::TimelineRow;
use domain::QueryPage;
use persistence_source::SourceReadAccess;
use persistence_sqlite::CaseReadAccess;
use std::path::Path;

use super::pagination::{query_timeline_filtered_for_case, query_timeline_for_case};
use super::query::{query_timeline, query_timeline_filtered};
use super::{TimelineQuery, TimelineServiceError};
use persistence_source::control::encode_source_scoped_id;
use source_kernel::resources::measure_rows;
use source_kernel::resources::metric;
use source_kernel::resources::report;
use source_kernel::resources::PerfSample;

#[derive(Debug, Clone)]
pub struct InstrumentedPage<T> {
    pub page: QueryPage<T>,
    pub performance_report: PerformanceReport,
}

pub fn query_timeline_for_case_instrumented(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &domain::CaseId,
    offset: u64,
    limit: u32,
) -> Result<InstrumentedPage<TimelineRow>, TimelineServiceError> {
    instrument(|| query_timeline_for_case(case_conn, case_root, case_id, offset, limit))
}

pub fn query_timeline_instrumented(
    conn: &(impl SourceReadAccess + ?Sized),
    offset: u64,
    limit: u32,
) -> Result<InstrumentedPage<TimelineRow>, TimelineServiceError> {
    instrument(|| query_timeline(conn, offset, limit))
}

pub fn query_timeline_filtered_instrumented(
    conn: &(impl SourceReadAccess + ?Sized),
    offset: u64,
    limit: u32,
    time_start: Option<&str>,
    time_end: Option<&str>,
    event_type: Option<&str>,
) -> Result<InstrumentedPage<TimelineRow>, TimelineServiceError> {
    instrument(|| query_timeline_filtered(conn, offset, limit, time_start, time_end, event_type))
}

pub fn query_timeline_filtered_for_case_instrumented(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &domain::CaseId,
    query: TimelineQuery<'_>,
) -> Result<InstrumentedPage<TimelineRow>, TimelineServiceError> {
    instrument(|| query_timeline_filtered_for_case(case_conn, case_root, case_id, query))
}

fn instrument<F>(operation: F) -> Result<InstrumentedPage<TimelineRow>, TimelineServiceError>
where
    F: FnOnce() -> Result<QueryPage<TimelineRow>, TimelineServiceError>,
{
    let (page, sample) = measure_rows(0, operation);
    let page = page?;
    let sample = PerfSample {
        rows: page.items.len() as u64,
        ..sample
    };
    Ok(InstrumentedPage {
        performance_report: timeline_query_report(sample, page.total),
        page,
    })
}

fn timeline_query_report(sample: PerfSample, total: u64) -> PerformanceReport {
    let prefix = "timeline.query";
    let mut metrics = vec![
        metric(
            format!("{prefix}.elapsedMs"),
            sample.elapsed_ms as f64,
            "ms",
        ),
        metric(format!("{prefix}.rows"), sample.rows as f64, "rows"),
        metric(format!("{prefix}.totalRows"), total as f64, "rows"),
    ];
    if let Some(rows_per_sec) = sample.rows_per_sec() {
        metrics.push(metric(
            format!("{prefix}.rowsPerSec"),
            rows_per_sec,
            "rows/s",
        ));
    }
    report(
        format!("{prefix}:{}:{}", sample.elapsed_ms, sample.rows),
        None,
        sample.elapsed_ms,
        format!(
            "Timeline query returned {} rows in {} ms",
            sample.rows, sample.elapsed_ms
        ),
        metrics,
    )
}

pub(super) fn timeline_event_to_row(event: domain::TimelineEvent) -> TimelineRow {
    TimelineRow {
        id: event.id.0,
        data_source_id: None,
        source_object_id: event.source_object_id,
        event_type: event.event_type,
        ts: event.timestamp.to_rfc3339(),
        title: event.title,
        description: event.description,
        parser_id: event.parser_id,
        parser_version: event.parser_version,
        confidence: event.confidence,
        source_attribution: event.source_attribution,
        attrs: event.attrs,
        evidence_ref: None,
        origin: None,
        source_ref: None,
    }
}

pub(super) fn timeline_event_to_source_row(
    event: domain::TimelineEvent,
    data_source_id: &domain::DataSourceId,
) -> TimelineRow {
    let mut row = timeline_event_to_row(event);
    row.id = encode_source_scoped_id(data_source_id, &row.id);
    row.data_source_id = Some(data_source_id.0.clone());
    if !row.source_object_id.is_empty() {
        row.source_object_id = encode_source_scoped_id(data_source_id, &row.source_object_id);
    }
    row
}
