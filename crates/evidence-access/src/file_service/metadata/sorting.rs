use domain::FileEntry;
use persistence_source::repositories::file_repo::{self, FileSortDirection, FileSortKey};
use persistence_sqlite::DbResult;
use transport::commands::{FileSortDirectionDto, FileSortKeyDto};

pub(crate) fn sort_entries(
    entries: &mut Vec<FileEntry>,
    sort_key: FileSortKeyDto,
    direction: FileSortDirectionDto,
) -> DbResult<()> {
    file_repo::sort_entries(
        entries,
        file_sort_key(sort_key),
        file_sort_direction(direction),
        false,
    )
}

pub(crate) fn file_sort_key(sort: FileSortKeyDto) -> FileSortKey {
    match sort {
        FileSortKeyDto::Name => FileSortKey::Name,
        FileSortKeyDto::Size => FileSortKey::Size,
        FileSortKeyDto::ModifiedAt => FileSortKey::ModifiedAt,
        FileSortKeyDto::Ext => FileSortKey::Ext,
    }
}

pub(crate) fn file_sort_direction(direction: FileSortDirectionDto) -> FileSortDirection {
    match direction {
        FileSortDirectionDto::Asc => FileSortDirection::Asc,
        FileSortDirectionDto::Desc => FileSortDirection::Desc,
    }
}
