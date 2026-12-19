use crate::OperationError;
use domain::{
    analysis_query::{CaseOverviewSnapshotDto, CorrelationSnapshot},
    evidence_lineage::EvidenceRef,
    evidence_task::ContentIndexCoverage,
    file_search::{SearchFileResultPage, SearchFilesRequest},
    graph_query::{GraphProvenanceEntry, GraphQuery, GraphQueryResult},
    report::{ExportReportRequest, ReportDocument},
    timeline::query::{TimelineFacetRequest, TimelineFacets, TimelineRequest, TimelineRow},
    CaseId, CaseMeta, QueryPage,
};
use persistence_sqlite::CaseReadView;
use std::path::Path;

/// Read-only case queries. Callers supply the active case and a borrowed read view.
pub trait QueryOperations {
    fn case_overview(
        &self,
        connection: CaseReadView<'_>,
        case_root: &Path,
        case_id: &CaseId,
    ) -> Result<CaseOverviewSnapshotDto, OperationError>;

    fn correlation_snapshot(
        &self,
        connection: CaseReadView<'_>,
        case_root: &Path,
        case_id: &CaseId,
    ) -> Result<CorrelationSnapshot, OperationError>;

    fn query_graph(
        &self,
        connection: CaseReadView<'_>,
        case_root: &Path,
        case_id: &CaseId,
        query: GraphQuery,
    ) -> Result<GraphQueryResult, OperationError>;

    fn provenance_chain(
        &self,
        connection: CaseReadView<'_>,
        case_root: &Path,
        case_id: &CaseId,
        edge_id: &str,
    ) -> Result<Vec<GraphProvenanceEntry>, OperationError>;

    fn read_report(
        &self,
        connection: CaseReadView<'_>,
        case_root: &Path,
        case: &CaseMeta,
        request: &ExportReportRequest,
    ) -> Result<ReportDocument, OperationError>;

    fn timeline_events(
        &self,
        connection: CaseReadView<'_>,
        case_root: &Path,
        case_id: &CaseId,
        request: &TimelineRequest,
    ) -> Result<QueryPage<TimelineRow>, OperationError>;

    fn timeline_event(
        &self,
        connection: CaseReadView<'_>,
        case_root: &Path,
        case_id: &CaseId,
        reference: &EvidenceRef,
    ) -> Result<Option<TimelineRow>, OperationError>;

    fn timeline_facets(
        &self,
        connection: CaseReadView<'_>,
        case_root: &Path,
        case_id: &CaseId,
        request: &TimelineFacetRequest,
    ) -> Result<TimelineFacets, OperationError>;

    fn search_files(
        &self,
        connection: CaseReadView<'_>,
        case_root: &Path,
        case_id: &CaseId,
        request: &SearchFilesRequest,
    ) -> Result<SearchFileResultPage, OperationError>;

    fn content_index_coverage(
        &self,
        connection: CaseReadView<'_>,
        case_root: &Path,
        case_id: &CaseId,
        data_source_id: &str,
    ) -> Result<ContentIndexCoverage, OperationError>;
}
