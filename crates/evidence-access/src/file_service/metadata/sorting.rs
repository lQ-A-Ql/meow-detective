use domain::file_catalog::{FileSortDirection as Direction, FileSortKey as SortKey};
use persistence_source::repositories::FileSortDirection;
use persistence_source::repositories::FileSortKey;

pub(crate) fn file_sort_key(sort: SortKey) -> FileSortKey {
    match sort {
        SortKey::Name => FileSortKey::Name,
        SortKey::Size => FileSortKey::Size,
        SortKey::ModifiedAt => FileSortKey::ModifiedAt,
        SortKey::Ext => FileSortKey::Ext,
    }
}

pub(crate) fn file_sort_direction(direction: Direction) -> FileSortDirection {
    match direction {
        Direction::Asc => FileSortDirection::Asc,
        Direction::Desc => FileSortDirection::Desc,
    }
}
