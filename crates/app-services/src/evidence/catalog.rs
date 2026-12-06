use domain::CaseId;
use evidence_access::file_service;
use transport::commands::{
    GetFileChildrenRequest, GetFileJumpContextRequest, GetFileRowsRequest, GetFileTreeRequest,
};
use transport::dto::{FileChildrenDto, FileJumpContextDto, FileRowsPageDto, FileTreeNodeDto};

pub struct EvidenceContext<'a> {
    pub connection: &'a rusqlite::Connection,
    pub case_root: &'a std::path::Path,
    pub case_id: &'a CaseId,
}

pub fn children(
    context: &EvidenceContext<'_>,
    request: &GetFileChildrenRequest,
) -> Result<FileChildrenDto, file_service::FileServiceError> {
    file_service::get_file_children_for_case(
        context.connection,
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
    request: &GetFileTreeRequest,
) -> Result<Vec<FileTreeNodeDto>, file_service::FileServiceError> {
    file_service::get_file_tree_for_case(
        context.connection,
        context.case_root,
        context.case_id,
        request.show_hidden,
    )
}

pub fn rows(
    context: &EvidenceContext<'_>,
    request: &GetFileRowsRequest,
) -> Result<FileRowsPageDto, file_service::FileServiceError> {
    file_service::get_file_rows_for_case(
        context.connection,
        context.case_root,
        context.case_id,
        request,
    )
}

pub fn jump(
    context: &EvidenceContext<'_>,
    request: &GetFileJumpContextRequest,
) -> Result<FileJumpContextDto, file_service::FileServiceError> {
    file_service::get_file_jump_context_for_case(
        context.connection,
        context.case_root,
        context.case_id,
        request,
    )
}
