use domain::structure::{NamespaceFilter, NamespaceOrdering, NamespaceQuery};
use persistence_source::{
    fjall::{CatalogEntryType, SourceReadSnapshot},
    runtime::ReadOnlySourceStorageHandle,
};

use super::{
    NamespaceSnapshotError, UnsupportedNamespaceFeature as Feature, FILE_NAMESPACE_ORDERING_ID,
    FILE_NAMESPACE_PROJECTION, MAX_NAMESPACE_PAGE_BYTES, MAX_NAMESPACE_PAGE_ROWS,
};

pub(super) enum IndexedQuery {
    All,
    Files {
        prefix: Option<String>,
    },
    Children {
        parent: String,
        directories_only: bool,
    },
    Single {
        id: String,
    },
    Empty,
}

pub(super) fn validate(
    query: &NamespaceQuery,
    root_id: Option<&str>,
    page_bytes: u64,
) -> Result<(), NamespaceSnapshotError> {
    query
        .validate()
        .map_err(|_| NamespaceSnapshotError::InvalidQuery)?;
    if query.cursor.is_some() || root_id.is_some_and(|id| id.is_empty() || id.contains('\0')) {
        return Err(NamespaceSnapshotError::InvalidQuery);
    }
    if query.page_size > MAX_NAMESPACE_PAGE_ROWS {
        return Err(NamespaceSnapshotError::PageRows {
            requested: query.page_size,
            limit: MAX_NAMESPACE_PAGE_ROWS,
        });
    }
    if page_bytes == 0 {
        return Err(NamespaceSnapshotError::InvalidQuery);
    }
    if page_bytes > MAX_NAMESPACE_PAGE_BYTES {
        return Err(NamespaceSnapshotError::PageBytes {
            required: page_bytes,
            limit: MAX_NAMESPACE_PAGE_BYTES,
        });
    }
    if !matches!(&query.ordering, NamespaceOrdering::Native { ordering_id }
        if ordering_id == FILE_NAMESPACE_ORDERING_ID)
    {
        return Err(NamespaceSnapshotError::Unsupported(Feature::Ordering));
    }
    if query.fields.len() != 1 || !query.fields.contains(FILE_NAMESPACE_PROJECTION) {
        return Err(NamespaceSnapshotError::Unsupported(Feature::Projection));
    }
    Ok(())
}

impl IndexedQuery {
    pub(super) fn new(
        native: &ReadOnlySourceStorageHandle,
        snapshot: &SourceReadSnapshot,
        source: &str,
        query: &NamespaceQuery,
        root_id: Option<&str>,
    ) -> Result<Self, NamespaceSnapshotError> {
        let (kind, prefix) = filters(query)?;
        let root = root_id
            .map(|id| native.catalog_get(snapshot, source, id))
            .transpose()?
            .flatten();
        if root_id.is_some() && root.is_none() {
            return Err(NamespaceSnapshotError::MissingEntry);
        }
        match root {
            Some(record) if record.entry_type == CatalogEntryType::File => {
                if kind == Some(false)
                    || prefix.as_ref().is_some_and(|p| !record.path.starts_with(p))
                {
                    return Ok(Self::Empty);
                }
                Ok(Self::Single { id: record.id })
            }
            Some(record) => {
                if prefix.is_some() || kind == Some(true) {
                    return Err(NamespaceSnapshotError::Unsupported(Feature::CompoundFilter));
                }
                Ok(Self::Children {
                    parent: record.id,
                    directories_only: kind == Some(false),
                })
            }
            None => match (kind, prefix) {
                (None, None) => Ok(Self::All),
                (Some(true), prefix) => Ok(Self::Files { prefix }),
                (Some(false), _) => Err(NamespaceSnapshotError::Unsupported(Feature::EntryKind)),
                (None, Some(_)) => Err(NamespaceSnapshotError::Unsupported(Feature::PathPrefix)),
            },
        }
    }
}

fn filters(
    query: &NamespaceQuery,
) -> Result<(Option<bool>, Option<String>), NamespaceSnapshotError> {
    let mut kind = None;
    let mut prefix = None;
    for filter in &query.filters {
        match filter {
            NamespaceFilter::NamePrefix { .. } => {
                return Err(NamespaceSnapshotError::Unsupported(Feature::NamePrefix));
            }
            NamespaceFilter::NativePredicate { .. } => {
                return Err(NamespaceSnapshotError::Unsupported(
                    Feature::NativePredicate,
                ));
            }
            NamespaceFilter::PathPrefix { value } => {
                if value.contains('\0') {
                    return Err(NamespaceSnapshotError::InvalidQuery);
                }
                if prefix.replace(value.clone()).is_some() {
                    return Err(NamespaceSnapshotError::Unsupported(Feature::CompoundFilter));
                }
            }
            NamespaceFilter::EntryKind { native_kind } => {
                let file = match native_kind.as_str() {
                    "file" => true,
                    "directory" => false,
                    _ => return Err(NamespaceSnapshotError::Unsupported(Feature::EntryKind)),
                };
                if kind.replace(file).is_some() {
                    return Err(NamespaceSnapshotError::Unsupported(Feature::CompoundFilter));
                }
            }
        }
    }
    Ok((kind, prefix))
}
