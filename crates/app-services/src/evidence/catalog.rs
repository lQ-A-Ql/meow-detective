use domain::file_catalog::{
    FileChildrenPage, FileChildrenRequest, FileJumpContext, FileJumpRequest, FileRowsPage,
    FileRowsRequest, FileTreeNode, FileTreeRequest,
};
use domain::CaseId;
use evidence_access::file_service;

pub struct EvidenceContext<'a> {
    pub connection: persistence_sqlite::CaseReadView<'a>,
    pub case_root: &'a std::path::Path,
    pub case_id: &'a CaseId,
}

pub fn children(
    context: &EvidenceContext<'_>,
    request: &FileChildrenRequest,
) -> Result<FileChildrenPage, file_service::FileServiceError> {
    file_service::get_file_children_for_case(
        &context.connection,
        context.case_root,
        context.case_id,
        &request.parent_id,
        request.offset,
        request.limit,
        request.show_hidden,
    )
}

pub fn tree(
    context: &EvidenceContext<'_>,
    request: &FileTreeRequest,
) -> Result<Vec<FileTreeNode>, file_service::FileServiceError> {
    file_service::get_file_tree_for_case(
        &context.connection,
        context.case_root,
        context.case_id,
        request.show_hidden,
    )
}

pub fn metadata(
    context: &EvidenceContext<'_>,
    file_ref: &domain::evidence_lineage::EvidenceRef,
) -> Result<domain::file_catalog::FileEntryRow, file_service::FileServiceError> {
    file_service::get_file_metadata_for_ref(
        &context.connection,
        context.case_root,
        context.case_id,
        file_ref,
    )
}

pub fn rows(
    context: &EvidenceContext<'_>,
    request: &FileRowsRequest,
) -> Result<FileRowsPage, file_service::FileServiceError> {
    file_service::get_file_rows_for_case(
        &context.connection,
        context.case_root,
        context.case_id,
        request,
    )
}

/// Queries an explicit source's root or directory through the shared catalog reader.
pub fn source_rows(
    context: &EvidenceContext<'_>,
    source_id: &domain::DataSourceId,
    request: &FileRowsRequest,
) -> Result<FileRowsPage, file_service::FileServiceError> {
    file_service::get_file_rows_for_source_case(
        &context.connection,
        context.case_root,
        context.case_id,
        source_id,
        request,
    )
}

pub fn jump(
    context: &EvidenceContext<'_>,
    request: &FileJumpRequest,
) -> Result<FileJumpContext, file_service::FileServiceError> {
    file_service::get_file_jump_context_for_case(
        &context.connection,
        context.case_root,
        context.case_id,
        request,
    )
}
