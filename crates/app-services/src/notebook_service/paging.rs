use infrastructure::paging::{decode_opaque_cursor, encode_opaque_cursor};
use persistence_sqlite::repositories::notebook_repo::{NotebookPageKey, NotebookRepo};
use serde::{de::DeserializeOwned, Deserialize, Serialize};

use super::NotebookError;

#[derive(Debug)]
pub struct NotebookPage<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Cursor<Key = NotebookPageKey> {
    case_id: String,
    collection: Collection,
    revision: u64,
    query: String,
    after: Option<Key>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Collection {
    Entries,
    Steps,
    Thread,
}

pub(super) fn limit(value: Option<u32>) -> Result<u32, NotebookError> {
    let limit = value.unwrap_or(100);
    if !(1..=500).contains(&limit) {
        return Err(NotebookError::Invalid(
            "notebook page size must be between 1 and 500",
        ));
    }
    Ok(limit)
}

pub(super) fn begin<Key: Serialize + DeserializeOwned>(
    repo: &NotebookRepo<'_>,
    case_id: &str,
    collection: Collection,
    query: &impl Serialize,
    cursor: Option<&str>,
) -> Result<Cursor<Key>, NotebookError> {
    let revision = match collection {
        Collection::Entries | Collection::Thread => repo.entries_revision(case_id)?,
        Collection::Steps => repo.steps_revision(case_id)?,
    };
    let query = domain::structure::canonical_identity("notebook-query-v1", query)
        .map_err(|error| NotebookError::Other(error.to_string()))?;
    if let Some(encoded) = cursor {
        let value: Cursor<Key> = decode_opaque_cursor(encoded)
            .map_err(|_| NotebookError::Invalid("notebook cursor is invalid"))?;
        if value.case_id != case_id
            || value.collection != collection
            || value.revision != revision
            || value.query != query
        {
            return Err(NotebookError::StaleCursor);
        }
        return Ok(value);
    }
    Ok(Cursor {
        case_id: case_id.into(),
        collection,
        revision,
        query,
        after: None,
    })
}

impl<Key: Serialize> Cursor<Key> {
    pub(super) fn after(&self) -> Option<&Key> {
        self.after.as_ref()
    }

    pub(super) fn finish<T>(
        mut self,
        mut items: Vec<T>,
        limit: u32,
        position: impl FnOnce(&T) -> Key,
    ) -> Result<NotebookPage<T>, NotebookError> {
        let more = items.len() > limit as usize;
        items.truncate(limit as usize);
        let next_cursor = if more {
            self.after = items.last().map(position);
            Some(
                encode_opaque_cursor(&self)
                    .map_err(|error| NotebookError::Other(error.to_string()))?,
            )
        } else {
            None
        };
        Ok(NotebookPage { items, next_cursor })
    }
}
