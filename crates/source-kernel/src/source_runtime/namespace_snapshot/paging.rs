use domain::structure::canonical_identity_digest as digest;
use domain::FileEntry;
use persistence_source::{runtime::StorageRuntimeError, store::ScanDirection};

use super::{
    cursor::{CursorState, Position, CURSOR_TOKEN_LENGTH},
    query::IndexedQuery,
    FileNamespaceSnapshot, NamespaceSnapshotError, NamespaceSnapshotPage,
};

pub(super) struct PageCandidate {
    pub page: NamespaceSnapshotPage,
    pub next: Option<CursorState>,
}

pub(super) fn collect(
    owner: &FileNamespaceSnapshot,
    state: &CursorState,
) -> Result<PageCandidate, NamespaceSnapshotError> {
    let mut entries = Vec::new();
    let mut position = state.position.clone();
    let mut entries_bytes = 0usize;
    let mut accepted_next = None;
    loop {
        let records = read_many(owner, &position)?;
        if records.is_empty() {
            return finish(owner, state, entries, None);
        }
        for (entry, next) in records {
            let length = serde_json::to_vec(&entry)?.len();
            let candidate_bytes = entries_bytes
                .checked_add(length)
                .ok_or(NamespaceSnapshotError::Overflow)?;
            let required = serialized_page_bytes(
                owner,
                state.ordinal,
                candidate_bytes,
                entries.len() + 1,
                next.is_none(),
            )?;
            if required > owner.page_bytes {
                if entries.is_empty() {
                    return Err(NamespaceSnapshotError::PageBytes {
                        required,
                        limit: owner.page_bytes,
                    });
                }
                return finish(owner, state, entries, accepted_next);
            }
            entries_bytes = candidate_bytes;
            entries.push(entry);
            if entries.len() >= owner.page_rows || next.is_none() {
                return finish(owner, state, entries, next);
            }
            accepted_next = next;
            position = accepted_next
                .clone()
                .expect("nonterminal page cursor is missing");
        }
    }
}

fn read_many(
    owner: &FileNamespaceSnapshot,
    position: &Position,
) -> Result<Vec<(FileEntry, Option<Position>)>, NamespaceSnapshotError> {
    if let IndexedQuery::Files { prefix } = &owner.indexed {
        return read_file_page(owner, position, prefix.as_deref());
    }
    read_catalog_page(owner, position)
}

fn serialized_page_bytes(
    owner: &FileNamespaceSnapshot,
    first_ordinal: u64,
    entries_bytes: usize,
    count: usize,
    eof: bool,
) -> Result<u64, NamespaceSnapshotError> {
    let empty = NamespaceSnapshotPage {
        entries: vec![],
        next_cursor: (!eof).then(|| "0".repeat(CURSOR_TOKEN_LENGTH)),
        page_sha256: "0".repeat(64),
        eof_witness: eof.then(|| "0".repeat(64)),
        snapshot_id: owner.snapshot_id.clone(),
        query_sha256: owner.query_sha256.clone(),
        first_ordinal,
    };
    Ok((serde_json::to_vec(&empty)?.len() + entries_bytes + count.saturating_sub(1)) as u64)
}

fn read_catalog_page(
    owner: &FileNamespaceSnapshot,
    position: &Position,
) -> Result<Vec<(FileEntry, Option<Position>)>, NamespaceSnapshotError> {
    let source = &owner.scope.source().source_id;
    let key = match position {
        Position::Start => None,
        Position::Key(key) => Some(key.as_slice()),
        Position::Path { .. } => return Err(NamespaceSnapshotError::InvalidCatalog),
    };
    let page = match &owner.indexed {
        IndexedQuery::Empty => return Ok(vec![]),
        IndexedQuery::Single { id } => {
            let entry = owner
                .native
                .catalog_get(&owner.snapshot, source, id)?
                .ok_or(NamespaceSnapshotError::MissingEntry)?;
            return Ok(vec![(
                persistence_source::repositories::file_repo::file_entry(entry),
                None,
            )]);
        }
        IndexedQuery::All => owner.native.catalog_list_all(
            &owner.snapshot,
            source,
            key,
            ScanDirection::Forward,
            owner.page_rows,
        )?,
        IndexedQuery::Children {
            parent,
            directories_only: false,
        } => owner.native.catalog_list_by_parent(
            &owner.snapshot,
            source,
            Some(parent),
            key,
            ScanDirection::Forward,
            owner.page_rows,
        )?,
        IndexedQuery::Children {
            parent,
            directories_only: true,
        } => owner.native.catalog_list_directories_by_parent(
            &owner.snapshot,
            source,
            Some(parent),
            key,
            ScanDirection::Forward,
            owner.page_rows,
        )?,
        IndexedQuery::Files { .. } => return Err(NamespaceSnapshotError::InvalidCatalog),
    };
    if page.records.len() > owner.page_rows || page.records.is_empty() && page.next_cursor.is_some()
    {
        return Err(NamespaceSnapshotError::InvalidCatalog);
    }
    let eof = page.next_cursor.is_none();
    let mut result = Vec::with_capacity(page.records.len());
    for record in page.records {
        if record.data_source_id != *source {
            return Err(NamespaceSnapshotError::InvalidCatalog);
        }
        let key = match &owner.indexed {
            IndexedQuery::All => record.record_cursor(),
            IndexedQuery::Children {
                directories_only, ..
            } => record.parent_cursor(*directories_only),
            _ => return Err(NamespaceSnapshotError::InvalidCatalog),
        }
        .map_err(StorageRuntimeError::Source)?;
        result.push((
            persistence_source::repositories::file_repo::file_entry(record),
            Some(Position::Key(key)),
        ));
    }
    if eof {
        if let Some((_, next)) = result.last_mut() {
            *next = None;
        }
    }
    Ok(result)
}

fn read_file_page(
    owner: &FileNamespaceSnapshot,
    position: &Position,
    prefix: Option<&str>,
) -> Result<Vec<(FileEntry, Option<Position>)>, NamespaceSnapshotError> {
    let after = match position {
        Position::Start => prefix.map(|prefix| (prefix, "")),
        Position::Path { path, id } => Some((path.as_str(), id.as_str())),
        Position::Key(_) => return Err(NamespaceSnapshotError::InvalidCatalog),
    };
    let source = &owner.scope.source().source_id;
    let page =
        owner
            .native
            .catalog_files_by_path(&owner.snapshot, source, after, owner.page_rows)?;
    if page.records.len() > owner.page_rows || page.records.is_empty() && page.next_cursor.is_some()
    {
        return Err(NamespaceSnapshotError::InvalidCatalog);
    }
    let mut eof = page.next_cursor.is_none();
    let mut result = Vec::with_capacity(page.records.len());
    for record in page.records {
        let entry = persistence_source::repositories::file_repo::file_entry(record);
        if !entry.is_file() || entry.data_source_id.0 != *source {
            return Err(NamespaceSnapshotError::InvalidCatalog);
        }
        if prefix.is_some_and(|prefix| !entry.path.starts_with(prefix)) {
            eof = true;
            break;
        }
        let next = Position::Path {
            path: entry.path.clone(),
            id: entry.id.0.clone(),
        };
        result.push((entry, Some(next)));
    }
    if eof {
        if let Some((_, next)) = result.last_mut() {
            *next = None;
        }
    }
    Ok(result)
}

pub(super) fn page_digest(
    owner: &FileNamespaceSnapshot,
    state: &CursorState,
    entries: &[FileEntry],
    eof: bool,
) -> Result<String, NamespaceSnapshotError> {
    Ok(digest(
        "file-namespace-page-v1",
        &(
            &owner.snapshot_id,
            &owner.query_sha256,
            state.ordinal,
            &state.previous_page_sha256,
            entries,
            eof,
        ),
    )?)
}

fn finish(
    owner: &FileNamespaceSnapshot,
    state: &CursorState,
    entries: Vec<FileEntry>,
    next_position: Option<Position>,
) -> Result<PageCandidate, NamespaceSnapshotError> {
    let ordinal = state
        .ordinal
        .checked_add(entries.len() as u64)
        .ok_or(NamespaceSnapshotError::Overflow)?;
    let page_sha256 = page_digest(owner, state, &entries, next_position.is_none())?;
    let next = next_position.map(|position| CursorState {
        position,
        ordinal,
        previous_page_sha256: page_sha256.clone(),
    });
    let next_cursor = next
        .as_ref()
        .map(|next| owner.cursors.token(next))
        .transpose()?;
    let eof_witness = if next.is_none() {
        Some(digest(
            "file-namespace-eof-v1",
            &(
                &owner.snapshot_id,
                &owner.query_sha256,
                ordinal,
                &page_sha256,
            ),
        )?)
    } else {
        None
    };
    let page = NamespaceSnapshotPage {
        entries,
        next_cursor,
        page_sha256,
        eof_witness,
        snapshot_id: owner.snapshot_id.clone(),
        query_sha256: owner.query_sha256.clone(),
        first_ordinal: state.ordinal,
    };
    let required = serde_json::to_vec(&page)?.len() as u64;
    if required > owner.page_bytes {
        return Err(NamespaceSnapshotError::PageBytes {
            required,
            limit: owner.page_bytes,
        });
    }
    Ok(PageCandidate { page, next })
}
