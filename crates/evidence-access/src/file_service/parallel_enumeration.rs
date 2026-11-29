use super::catalog_walk::{self, FilesystemFactory, WalkReader, WalkSettings};
use domain::FileEntryId;
use persistence_source::repositories::file_repo::FileRepo;
use persistence_sqlite::{DbError, DbResult};
use rusqlite::Connection;
use std::sync::atomic::AtomicBool;

pub fn enumerate_partition_parallel_with_factory(
    conn: &Connection,
    placeholder_id: &FileEntryId,
    worker_count: usize,
    factory: FilesystemFactory,
    root_name: &str,
    progress: Option<&dyn Fn(u32)>,
    cancel: Option<&AtomicBool>,
) -> DbResult<super::EnumerationStats> {
    let token = AtomicBool::new(false);
    let cancel = cancel.unwrap_or(&token);
    if cancel.load(std::sync::atomic::Ordering::Acquire) {
        return Err(DbError::System("Catalog enumeration cancelled".into()));
    }
    let repo = FileRepo::new(conn);
    let mut root = repo
        .find_by_id(placeholder_id)?
        .ok_or_else(|| DbError::System("Partition root is missing".into()))?;
    let partition = repo
        .find_partition_index_by_id(placeholder_id)?
        .ok_or_else(|| DbError::System("Partition identity is missing".into()))?;
    root.name = root_name.into();
    root.path.clear();
    let database = conn
        .path()
        .ok_or_else(|| DbError::System("Catalog requires a workspace database".into()))?;
    let workspace = std::path::Path::new(database)
        .parent()
        .ok_or_else(|| DbError::System("Catalog workspace is missing".into()))?;
    let store = persistence_source::detail::open_store_for_write(conn)?
        .ok_or_else(|| DbError::System("Source detail storage is missing".into()))?;
    let repository =
        persistence_source::fjall::CatalogRecordStore::from_source_store((*store).clone());
    let root_record = persistence_source::detail::file_record(&root);
    let callback = |entries, _| {
        if let Some(progress) = progress {
            progress(catalog_walk::progress_percent(entries))
        }
    };
    let (_, stats) = catalog_walk::with_catalog_walk(
        WalkSettings {
            source: &root.data_source_id,
            root: root.id.clone(),
            root_path: String::new(),
            workspace,
            cancel,
            progress: Some(&callback),
        },
        WalkReader::Factory {
            factory,
            workers: worker_count,
        },
        |walker| {
            repository
                .replace_subtree_streamed(
                    &root.data_source_id.0,
                    &root_record,
                    u32::try_from(partition)
                        .map_err(|_| DbError::System("Partition identity exceeds range".into()))?,
                    persistence_source::fjall::PersistMode::SyncAll,
                    || {
                        walker.next_batch().map(|batch| {
                            batch.map(|rows| {
                                rows.iter()
                                    .map(persistence_source::detail::file_record)
                                    .collect()
                            })
                        })
                    },
                )
                .map_err(|error| match error {
                    persistence_source::fjall::CatalogStreamError::Storage(error) => {
                        DbError::System(error.to_string())
                    }
                    persistence_source::fjall::CatalogStreamError::Producer(error) => error,
                })
        },
    )?;
    if let Some(progress) = progress {
        progress(100)
    }
    Ok(stats)
}
