use super::catalog_walk::{self, WalkReader, WalkSettings};
use domain::FileEntryId;
use persistence_source::repositories::file_repo::FileRepo;
use persistence_source::SourceWriteAccess;
use persistence_sqlite::{DbError, DbResult};
use std::sync::atomic::AtomicBool;

pub fn enumerate_partition_parallel_with_readers(
    conn: &(impl SourceWriteAccess + ?Sized),
    placeholder_id: &FileEntryId,
    readers: Vec<Box<dyn evidence_core::FileSystemReader + Send>>,
    root_name: &str,
    progress: Option<&dyn Fn(u32)>,
    cancel: Option<&AtomicBool>,
    deadline_unix_ms: Option<u64>,
) -> DbResult<super::EnumerationStats> {
    enumerate_partition(
        conn,
        placeholder_id,
        WalkReader::Prepared { readers },
        Some(root_name),
        progress,
        cancel,
        deadline_unix_ms,
    )
}

pub(super) fn enumerate_partition(
    conn: &(impl SourceWriteAccess + ?Sized),
    placeholder_id: &FileEntryId,
    reader: WalkReader<'_>,
    root_name: Option<&str>,
    progress: Option<&dyn Fn(u32)>,
    cancel: Option<&AtomicBool>,
    deadline_unix_ms: Option<u64>,
) -> DbResult<super::EnumerationStats> {
    let token = AtomicBool::new(false);
    let cancel = cancel.unwrap_or(&token);
    catalog_walk::check_control(cancel, deadline_unix_ms)?;
    let repo = FileRepo::new(conn);
    let mut root = repo
        .find_by_id(placeholder_id)?
        .ok_or_else(|| DbError::System("Partition root is missing".into()))?;
    let partition = repo
        .find_partition_index_by_id(placeholder_id)?
        .ok_or_else(|| DbError::System("Partition identity is missing".into()))?;
    let root_path = match &reader {
        WalkReader::Borrowed(filesystem) => {
            let node = filesystem.root()?;
            super::partition_roots::apply_real_root_metadata(&mut root, &node, root_name);
            node.path
        }
        WalkReader::Prepared { .. } => {
            root.name = root_name.expect("prepared partitions have a name").into();
            root.path.clear();
            String::new()
        }
    };
    let database = conn
        .database_path()
        .ok_or_else(|| DbError::System("Catalog requires a workspace database".into()))?;
    let workspace = database
        .as_path()
        .parent()
        .ok_or_else(|| DbError::System("Catalog workspace is missing".into()))?;
    let store = persistence_source::runtime::open_store_for_write(conn)?
        .ok_or_else(|| DbError::System("Source detail storage is missing".into()))?;
    let repository =
        persistence_source::store::CatalogRecordStore::from_source_store((*store).clone());
    let root_record = persistence_source::repositories::file_repo::file_record(&root);
    let callback = |entries, _| {
        if let Some(progress) = progress {
            progress(catalog_walk::progress_percent(entries))
        }
    };
    let (_, stats) = catalog_walk::with_catalog_walk(
        WalkSettings {
            source: &root.data_source_id,
            root: root.id.clone(),
            root_path,
            workspace,
            cancel,
            deadline_unix_ms,
            progress: Some(&callback),
        },
        reader,
        |walker| {
            repository
                .replace_subtree_streamed(
                    &root.data_source_id.0,
                    &root_record,
                    u32::try_from(partition)
                        .map_err(|_| DbError::System("Partition identity exceeds range".into()))?,
                    persistence_source::store::PersistMode::SyncAll,
                    || {
                        walker.next_batch().map(|batch| {
                            batch.map(|rows| {
                                rows.iter()
                                    .map(persistence_source::repositories::file_repo::file_record)
                                    .collect()
                            })
                        })
                    },
                )
                .map_err(|error| match error {
                    persistence_source::store::CatalogStreamError::Storage(error) => {
                        DbError::System(error.to_string())
                    }
                    persistence_source::store::CatalogStreamError::Producer(error) => error,
                })
        },
    )?;
    if let Some(progress) = progress {
        progress(100)
    }
    Ok(stats)
}
