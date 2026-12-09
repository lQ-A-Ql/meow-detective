use crate::datasource_service;
use domain::{DataSourceId, EntryType, FileEntry, FileEntryId};
use evidence_core::FsNode;
use persistence_source::fjall::{CatalogRecordStore, CatalogStreamError};
use persistence_source::repositories::file_repo::FileRepo;
use persistence_sqlite::DbResult;
use rusqlite::Connection;
use std::sync::atomic::AtomicBool;
use uuid::Uuid;

pub(crate) const PARTITION_PLACEHOLDER_PREFIX: &str = "__partition_placeholder__/";

pub fn insert_partition_placeholder_root(
    conn: &Connection,
    data_source_id: &DataSourceId,
    partition_index: usize,
    root_name: &str,
    status: &str,
) -> DbResult<FileEntryId> {
    let root_id = FileEntryId(Uuid::new_v4().to_string());
    let root_entry = FileEntry {
        id: root_id.clone(),
        parent_id: None,
        data_source_id: data_source_id.clone(),
        path: format!("{PARTITION_PLACEHOLDER_PREFIX}{partition_index}/{status}"),
        name: root_name.to_string(),
        entry_type: EntryType::Directory,
        size: None,
        ext: None,
        deleted: false,
        hidden: false,
        system: false,
        encrypted: false,
        read_only: false,
        archive: false,
        unix_mode: None,
        created_at: None,
        modified_at: None,
        accessed_at: None,
        changed_at: None,
        hash_sha256: None,
    };

    let tx = conn.unchecked_transaction()?;
    {
        let repo = FileRepo::new(&tx);
        repo.insert_batch_unchecked(&[root_entry])?;
        repo.set_partition_index_by_id(&root_id, partition_index)?;
    }
    tx.commit()?;
    Ok(root_id)
}

pub fn remove_partition_placeholder_root(
    conn: &Connection,
    data_source_id: &DataSourceId,
    partition_index: usize,
) -> DbResult<usize> {
    let pattern = format!("{PARTITION_PLACEHOLDER_PREFIX}{partition_index}/*");
    let deleted =
        FileRepo::new(conn).remove_partition_placeholder_root(&data_source_id.0, &pattern)?;
    Ok(deleted)
}

pub fn replace_placeholder_root_with_real(
    conn: &Connection,
    placeholder_id: &FileEntryId,
    fs: &dyn evidence_core::FileSystemReader,
    root_name_override: Option<&str>,
    progress_fn: Option<&dyn Fn(u32)>,
) -> DbResult<super::EnumerationStats> {
    replace_placeholder_root_with_real_and_cancel(
        conn,
        placeholder_id,
        fs,
        root_name_override,
        progress_fn,
        None,
        None,
    )
}

pub fn replace_placeholder_root_with_real_and_cancel(
    conn: &Connection,
    placeholder_id: &FileEntryId,
    fs: &dyn evidence_core::FileSystemReader,
    root_name_override: Option<&str>,
    progress_fn: Option<&dyn Fn(u32)>,
    cancel_token: Option<&AtomicBool>,
    deadline_unix_ms: Option<u64>,
) -> DbResult<super::EnumerationStats> {
    let root = fs.root()?;
    replace_placeholder_native(
        conn,
        placeholder_id,
        fs,
        root_name_override,
        progress_fn,
        (cancel_token, deadline_unix_ms),
        &root,
    )
}

fn replace_placeholder_native(
    conn: &Connection,
    placeholder_id: &FileEntryId,
    fs: &dyn evidence_core::FileSystemReader,
    root_name_override: Option<&str>,
    progress_fn: Option<&dyn Fn(u32)>,
    control: (Option<&AtomicBool>, Option<u64>),
    root: &FsNode,
) -> DbResult<super::EnumerationStats> {
    let (cancel_token, deadline_unix_ms) = control;
    let source_id = persistence_source::control::identity::source_id(conn)?
        .ok_or_else(|| persistence_sqlite::DbError::System("source identity is missing".into()))?;
    let source = persistence_source::runtime::require_source_store(conn)?;
    let manifest = persistence_source::fjall::read_source_generation_manifest(&source, &source_id)
        .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
    let repository = CatalogRecordStore::from_source_store((*source).clone());
    let mut root_entry = FileRepo::new(conn)
        .find_by_id(placeholder_id)?
        .ok_or_else(|| {
            persistence_sqlite::DbError::System("Partition placeholder root not found".to_string())
        })?;
    let partition_index = root_entry
        .parent_id
        .is_none()
        .then(|| FileRepo::new(conn).find_partition_index_by_id(placeholder_id))
        .transpose()?
        .flatten()
        .ok_or_else(|| {
            persistence_sqlite::DbError::System(format!(
                "Partition placeholder '{}' is missing partition_index",
                placeholder_id.0
            ))
        })?;
    apply_real_root_metadata(&mut root_entry, root, root_name_override);
    let root_record = persistence_source::repositories::file_repo::file_record(&root_entry);
    let database = conn.path().ok_or_else(|| {
        persistence_sqlite::DbError::System("Catalog database path is missing".into())
    })?;
    let workspace = std::path::Path::new(database).parent().ok_or_else(|| {
        persistence_sqlite::DbError::System("Catalog workspace is missing".into())
    })?;
    let cancel = AtomicBool::new(false);
    let callback = |entries, _| {
        if let Some(progress) = progress_fn {
            progress(super::catalog_walk::progress_percent(entries))
        }
    };
    let (_, stats) = super::catalog_walk::with_catalog_walk(
        super::catalog_walk::WalkSettings {
            source: &root_entry.data_source_id,
            root: root_entry.id.clone(),
            root_path: root.path.clone(),
            workspace,
            cancel: cancel_token.unwrap_or(&cancel),
            deadline_unix_ms,
            progress: Some(&callback),
        },
        super::catalog_walk::WalkReader::Borrowed(fs),
        |walker| {
            repository
                .replace_subtree_streamed(
                    &source_id,
                    &root_record,
                    u32::try_from(partition_index).map_err(|_| {
                        persistence_sqlite::DbError::System(
                            "partition index exceeds Fjall range".into(),
                        )
                    })?,
                    persistence_source::fjall::PersistMode::SyncAll,
                    || {
                        walker.next_batch().map(|batch| {
                            batch.map(|entries| {
                                entries
                                    .into_iter()
                                    .map(|entry| {
                                        persistence_source::repositories::file_repo::file_record(
                                            &entry,
                                        )
                                    })
                                    .collect()
                            })
                        })
                    },
                )
                .map_err(|error| match error {
                    CatalogStreamError::Storage(error) => {
                        persistence_sqlite::DbError::System(error.to_string())
                    }
                    CatalogStreamError::Producer(error) => error,
                })
        },
    )?;
    persistence_source::fjall::replace_source_generation(
        &source,
        &source_id,
        &format!("partition-{}", Uuid::new_v4()),
        &manifest.projection_batch_digest,
    )
    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
    if let Some(progress) = progress_fn {
        progress(100)
    }
    Ok(stats)
}

fn apply_real_root_metadata(
    entry: &mut FileEntry,
    root: &FsNode,
    root_name_override: Option<&str>,
) {
    entry.path = String::new();
    entry.name = root_name_override.unwrap_or(&root.name).to_string();
    entry.entry_type = EntryType::Directory;
    entry.size = None;
    entry.ext = None;
    entry.deleted = false;
    entry.hidden = root.hidden;
    entry.system = root.system;
    entry.encrypted = root.encrypted;
    entry.read_only = root.read_only;
    entry.archive = root.archive;
    entry.unix_mode = root.unix_mode;
    entry.created_at = root.created_at;
    entry.modified_at = root.modified_at;
    entry.accessed_at = root.accessed_at;
    entry.changed_at = root.changed_at;
    entry.hash_sha256 = None;
}

pub(crate) fn directory_depth(entry: &FileEntry) -> u32 {
    if entry.path.is_empty() {
        return 0;
    }

    std::path::Path::new(&entry.path)
        .components()
        .filter(|component| matches!(component, std::path::Component::Normal(_)))
        .count() as u32
}

pub fn partition_placeholder_status(entry: &FileEntry) -> Option<&str> {
    let rest = entry.path.strip_prefix(PARTITION_PLACEHOLDER_PREFIX)?;
    if rest.is_empty() {
        return None;
    }
    match rest.split_once('/') {
        Some((index, status))
            if index.chars().all(|c| c.is_ascii_digit()) && !status.is_empty() =>
        {
            Some(status)
        }
        _ => Some(rest),
    }
}

pub(crate) fn looks_like_partition_root_name(name: &str) -> bool {
    name.starts_with("Partition ") || name.starts_with("Volume")
}

pub(crate) fn looks_like_raw_fs_root_name(name: &str) -> bool {
    matches!(name.trim(), "\\" | "/" | ".")
}

pub(crate) fn mft_entry_partition_index(entry_id: &str) -> Option<usize> {
    let mut parts = entry_id.split(':');
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some("mft"), Some(partition), Some(_record), None) => partition.parse().ok(),
        _ => None,
    }
}

pub(crate) fn normalized_bare_root_name_from_partitions(
    entry: &FileEntry,
    partitions: &[crate::partition_query_service::PartitionRecord],
) -> String {
    let resolved = mft_entry_partition_index(&entry.id.0)
        .and_then(|idx| {
            partitions
                .iter()
                .find(|p| p.partition_index as usize == idx)
        })
        .or_else(|| {
            if partitions.len() == 1 {
                partitions.first()
            } else {
                None
            }
        });

    match resolved {
        Some(p) => datasource_service::partition_display_name(
            p.partition_index as usize,
            &p.kind_label,
            None,
            None,
        ),
        None => "Partition ? (UNKNOWN)".to_string(),
    }
}

#[cfg(test)]
#[path = "../../tests/unit/file_service/partition_roots.rs"]
mod tests;
