use persistence_source::repositories::file_repo::{FileSortDirection, FileSortKey};
use transport::commands::{FileSortDirectionDto, FileSortKeyDto};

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
