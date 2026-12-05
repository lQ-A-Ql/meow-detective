use crate::file_service::{
    metadata::{
        lookup::file_entry_to_dto,
        sorting::{file_sort_direction, file_sort_key},
    },
    FileServiceError,
};
use domain::FileEntryId;
use persistence_source::repositories::file_repo::FileRepo;
use rusqlite::Connection;
use transport::{commands::GetFileRowsRequest, dto::FileRowsPageDto};

pub fn get_file_rows_for_request(
    conn: &Connection,
    request: &GetFileRowsRequest,
) -> Result<FileRowsPageDto, FileServiceError> {
    let mut request = request.clone();
    request.validate().map_err(FileServiceError::InvalidInput)?;
    let repo = FileRepo::new(conn);

    let parent_entry = match request.parent_id.as_deref() {
        Some(parent_id) => {
            let parent = repo.find_by_id(&FileEntryId(parent_id.to_string()))?;
            match parent {
                Some(entry) if entry.entry_type == domain::EntryType::Directory => Some(entry),
                _ => {
                    return Ok(FileRowsPageDto {
                        rows: Vec::new(),
                        total_count: 0,
                        offset: request.offset,
                        limit: request.limit,
                        truncated: false,
                    })
                }
            }
        }
        None => None,
    };
    let parent_id = parent_entry.as_ref().map(|entry| &entry.id);
    let total_count = repo.count_entries_visible(parent_id, request.show_hidden)?;
    let page = repo.find_entries_page_visible_ordered(
        parent_id,
        request.offset,
        request.limit,
        request.show_hidden,
        file_sort_key(request.sort_key),
        file_sort_direction(request.sort_direction),
    )?;

    Ok(FileRowsPageDto {
        rows: page.iter().map(file_entry_to_dto).collect(),
        total_count,
        offset: request.offset,
        limit: request.limit,
        truncated: request.offset + (request.limit as u64) < total_count,
    })
}
