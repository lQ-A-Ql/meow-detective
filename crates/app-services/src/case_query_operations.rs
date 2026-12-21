use case_operations::{OperationError, QueryOperations};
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

impl QueryOperations for crate::CaseOperations {
    fn case_overview(
        &self,
        connection: CaseReadView<'_>,
        case_root: &Path,
        case_id: &CaseId,
    ) -> Result<CaseOverviewSnapshotDto, OperationError> {
        crate::analysis::get_case_overview_snapshot_for_case_read_only(
            &connection,
            case_root,
            &case_id.0,
        )
        .map_err(OperationError::new)
    }

    fn correlation_snapshot(
        &self,
        connection: CaseReadView<'_>,
        case_root: &Path,
        case_id: &CaseId,
    ) -> Result<CorrelationSnapshot, OperationError> {
        crate::analysis::get_correlation_snapshot_read_only_for_case(
            &connection,
            case_root,
            case_id,
        )
        .map_err(OperationError::new)
    }

    fn query_graph(
        &self,
        connection: CaseReadView<'_>,
        case_root: &Path,
        case_id: &CaseId,
        query: GraphQuery,
    ) -> Result<GraphQueryResult, OperationError> {
        crate::graph::query_graph_for_case_read_only(&connection, case_root, &case_id.0, query)
            .map_err(OperationError::new)
    }

    fn provenance_chain(
        &self,
        connection: CaseReadView<'_>,
        case_root: &Path,
        case_id: &CaseId,
        edge_id: &str,
    ) -> Result<Vec<GraphProvenanceEntry>, OperationError> {
        crate::graph::get_provenance_chain_for_case_read_only(
            &connection,
            case_root,
            &case_id.0,
            edge_id,
        )
        .map_err(OperationError::new)
    }

    fn read_report(
        &self,
        connection: CaseReadView<'_>,
        case_root: &Path,
        case: &CaseMeta,
        request: &ExportReportRequest,
    ) -> Result<ReportDocument, OperationError> {
        crate::investigation::read_report_document_for_case(
            &crate::investigation::ReportReadContext {
                connection,
                case,
                case_root,
                request,
                cancel: &std::sync::atomic::AtomicBool::new(false),
            },
        )
        .map_err(OperationError::new)
    }

    fn timeline_events(
        &self,
        connection: CaseReadView<'_>,
        case_root: &Path,
        case_id: &CaseId,
        request: &TimelineRequest,
    ) -> Result<QueryPage<TimelineRow>, OperationError> {
        crate::analysis::query_timeline_filtered_for_case(
            &connection,
            case_root,
            case_id,
            crate::analysis::TimelineQuery {
                offset: request.offset,
                limit: request.limit,
                time_start: request.time_start.as_deref(),
                time_end: request.time_end.as_deref(),
                event_type: request.event_type.as_deref(),
                cursor: request.cursor.as_deref(),
            },
        )
        .map_err(OperationError::new)
    }

    fn timeline_event(
        &self,
        connection: CaseReadView<'_>,
        case_root: &Path,
        case_id: &CaseId,
        reference: &EvidenceRef,
    ) -> Result<Option<TimelineRow>, OperationError> {
        crate::analysis::get_timeline_event_by_id_for_case(
            &connection,
            case_root,
            case_id,
            reference,
        )
        .map_err(OperationError::new)
    }

    fn timeline_facets(
        &self,
        connection: CaseReadView<'_>,
        case_root: &Path,
        case_id: &CaseId,
        request: &TimelineFacetRequest,
    ) -> Result<TimelineFacets, OperationError> {
        crate::analysis::get_timeline_facets_for_case(
            &connection,
            case_root,
            case_id,
            request.time_start.as_deref(),
            request.time_end.as_deref(),
            request.event_type.as_deref(),
            request.bucket_count,
        )
        .map_err(OperationError::new)
    }

    fn search_files(
        &self,
        connection: CaseReadView<'_>,
        case_root: &Path,
        case_id: &CaseId,
        request: &SearchFilesRequest,
    ) -> Result<SearchFileResultPage, OperationError> {
        crate::search::search_files_request_for_case(
            &connection,
            case_root,
            case_id,
            request,
            |_| {},
        )
        .map_err(OperationError::new)
    }

    fn content_index_coverage(
        &self,
        connection: CaseReadView<'_>,
        case_root: &Path,
        case_id: &CaseId,
        data_source_id: &str,
    ) -> Result<ContentIndexCoverage, OperationError> {
        crate::search::current_content_index_coverage(
            &connection,
            case_root,
            case_id,
            data_source_id,
        )
        .map_err(OperationError::new)
    }
}
