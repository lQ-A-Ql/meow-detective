use domain::FileEntry;
use persistence_fjall::{catalog_order_key, CatalogSort};
use persistence_sqlite::{DbError, DbResult};

use super::{FileSortDirection, FileSortKey};

impl From<FileSortKey> for CatalogSort {
    fn from(sort: FileSortKey) -> Self {
        match sort {
            FileSortKey::Name => Self::Name,
            FileSortKey::Size => Self::Size,
            FileSortKey::ModifiedAt => Self::Modified,
            FileSortKey::Ext => Self::Extension,
        }
    }
}

pub fn sort_entries(
    entries: &mut Vec<FileEntry>,
    sort: FileSortKey,
    direction: FileSortDirection,
    directories_only: bool,
) -> DbResult<()> {
    let mut ordered = std::mem::take(entries)
        .into_iter()
        .map(|entry| {
            let key = catalog_order_key(
                &crate::detail::file_record(&entry),
                sort.into(),
                direction == FileSortDirection::Desc,
                directories_only,
            )
            .map_err(|error| DbError::System(error.to_string()))?;
            Ok((key, entry))
        })
        .collect::<DbResult<Vec<_>>>()?;
    ordered.sort_by(|left, right| left.0.cmp(&right.0));
    entries.extend(ordered.into_iter().map(|(_, entry)| entry));
    Ok(())
}
