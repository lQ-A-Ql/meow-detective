use std::path::Path;

use domain::file_catalog::{
    FileChildrenPage, FileChildrenRequest, FileJumpContext, FileJumpRequest, FileRowsPage,
    FileRowsRequest, FileTreeNode,
};
use domain::{CaseId, DataSourceId, EntryType, FileEntryId};
use persistence_source::repositories::FileRepo;
use persistence_sqlite::CaseReadAccess;
use source_kernel::source_runtime::SourceReadScope;

use crate::file_service::{browse::get_file_children_lazy_with_visibility, FileServiceError};
use persistence_source::control::GlobalFileId;

use super::shared::{catalog_scope, resolve_catalog_file_reference};

fn wrap_tree_nodes(nodes: &mut [FileTreeNode]) {
    for node in nodes {
        if let Some(data_source_id) = &node.data_source_id {
            if !node.id.starts_with("ds:") {
                node.id = GlobalFileId::new(
                    DataSourceId(data_source_id.clone()),
                    FileEntryId(node.id.clone()),
                )
                .encode()
                .0;
            }
        }
    }
}

fn wrap_jump_context(context: &mut FileJumpContext, data_source_id: &DataSourceId) {
    wrap_row_id(&mut context.target, data_source_id);
    wrap_row_id(&mut context.directory, data_source_id);
    for id in &mut context.ancestor_directory_ids {
        if !id.starts_with("ds:") {
            *id = GlobalFileId::new(data_source_id.clone(), FileEntryId(id.clone()))
                .encode()
                .0;
        }
    }
    for node in &mut context.ancestor_nodes {
        if !node.id.starts_with("ds:") {
            node.id = GlobalFileId::new(data_source_id.clone(), FileEntryId(node.id.clone()))
                .encode()
                .0;
        }
        node.data_source_id = Some(data_source_id.0.clone());
    }
}

pub(super) fn wrap_row_id(
    row: &mut domain::file_catalog::FileEntryRow,
    data_source_id: &DataSourceId,
) {
    if !row.id.starts_with("ds:") {
        row.id = GlobalFileId::new(data_source_id.clone(), FileEntryId(row.id.clone()))
            .encode()
            .0;
    }
    if let Some(parent_id) = row.parent_id.clone() {
        if !parent_id.starts_with("ds:") {
            row.parent_id = Some(
                GlobalFileId::new(data_source_id.clone(), FileEntryId(parent_id))
                    .encode()
                    .0,
            );
        }
    }
}

pub fn get_file_tree_for_case(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &domain::CaseId,
    show_hidden: bool,
) -> Result<Vec<FileTreeNode>, FileServiceError> {
    let mut roots = Vec::new();
    for (source, _) in source_kernel::source_db::ready_data_sources(case_conn, case_id)? {
        let source_id = source.id;
        let scope = catalog_scope(case_conn, case_root, case_id, &source_id)?;
        let generation = scope.generation_ref()?;
        let source_conn = scope.open_control_reader()?;
        let mut nodes = crate::file_service::get_file_tree_real_with_visibility(
            &source_conn,
            show_hidden,
            &generation,
        )?;
        wrap_tree_nodes(&mut nodes);
        scope.validate_cached()?;
        roots.extend(nodes);
    }
    Ok(roots)
}

pub fn get_file_children_for_case(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    parent_id: &str,
    offset: u64,
    limit: u32,
    show_hidden: bool,
) -> Result<FileChildrenPage, FileServiceError> {
    let directory = GlobalFileId::parse(&FileEntryId(parent_id.to_owned()))?;
    let scope = catalog_scope(case_conn, case_root, case_id, &directory.data_source_id)?;
    children_from_scope(scope, &directory, offset, limit, show_hidden, false)
}

pub fn get_file_children_for_directory_ref(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    request: &FileChildrenRequest,
) -> Result<FileChildrenPage, FileServiceError> {
    let (directory, scope) =
        resolve_catalog_file_reference(case_conn, case_root, case_id, &request.directory_ref)?;
    children_from_scope(
        scope,
        &directory,
        request.offset,
        request.limit,
        request.show_hidden,
        true,
    )
}

fn children_from_scope(
    scope: SourceReadScope,
    directory: &GlobalFileId,
    offset: u64,
    limit: u32,
    show_hidden: bool,
    require_directory: bool,
) -> Result<FileChildrenPage, FileServiceError> {
    let source_conn = scope.open_control_reader()?;
    if require_directory {
        let entry = FileRepo::new(&source_conn)
            .find_by_id(&directory.local_id)?
            .ok_or_else(|| FileServiceError::not_found("Directory no longer exists"))?;
        if entry.entry_type != EntryType::Directory
            || entry.data_source_id != directory.data_source_id
        {
            return Err(FileServiceError::invalid_input(
                "Parent is not a directory in this source",
            ));
        }
    }
    let generation = scope.generation_ref()?;
    let mut children = get_file_children_lazy_with_visibility(
        &source_conn,
        &directory.local_id.0,
        offset,
        limit,
        show_hidden,
        &generation,
    )?;
    wrap_tree_nodes(&mut children.children);
    scope.validate_full()?;
    Ok(children)
}

pub fn get_file_rows_for_case(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    request: &FileRowsRequest,
) -> Result<FileRowsPage, FileServiceError> {
    let Some(parent_id) = request.parent_id.as_deref() else {
        return Ok(FileRowsPage {
            rows: Vec::new(),
            total_count: 0,
            offset: request.offset,
            limit: request.limit,
            truncated: false,
        });
    };
    let parent = GlobalFileId::parse(&FileEntryId(parent_id.to_owned()))?;
    super::file_page::get_file_rows_for_source_case(
        case_conn,
        case_root,
        case_id,
        &parent.data_source_id,
        request,
    )
}

pub fn get_file_jump_context_for_case(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    request: &FileJumpRequest,
) -> Result<FileJumpContext, FileServiceError> {
    let (global_id, scope) =
        resolve_catalog_file_reference(case_conn, case_root, case_id, &request.file_ref)?;
    let source_conn = scope.open_control_reader()?;
    let generation = scope.generation_ref()?;
    let mut context =
        crate::file_service::get_file_jump_context(&source_conn, request, &generation)?;
    wrap_jump_context(&mut context, &global_id.data_source_id);
    super::digests::apply_file_sha256(
        case_conn,
        case_root,
        case_id,
        &global_id.data_source_id,
        std::slice::from_mut(&mut context.target),
    )?;
    scope.validate_cached()?;
    scope.validate_full()?;
    Ok(context)
}
