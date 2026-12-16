use super::catalog_walk::{self, WalkReader, WalkSettings};
use domain::{DataSourceId, FileEntryId};
use evidence_core::{FileSystemDiagnostic, FileSystemReader};
use persistence_source::SourceWriteAccess;
use persistence_sqlite::{DbError, DbResult};
use std::sync::atomic::AtomicBool;

type EnumerationOptions<'a> = (
    Option<&'a str>,
    Option<&'a dyn Fn(u32)>,
    Option<&'a AtomicBool>,
    Option<u64>,
);

pub struct EnumerationStats {
    pub file_count: u64,
    pub dir_count: u64,
    pub total_size: u64,
    pub warnings: Vec<String>,
    pub diagnostics: Vec<FileSystemDiagnostic>,
}

impl EnumerationStats {
    pub fn incomplete_catalog_diagnostic_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.kind.affects_catalog_completeness())
            .count()
    }
}

pub fn enumerate_filesystem(
    conn: &(impl SourceWriteAccess + ?Sized),
    source: &DataSourceId,
    fs: &dyn FileSystemReader,
) -> DbResult<EnumerationStats> {
    enumerate_filesystem_with_root_name_and_cancel(conn, source, fs, None, None, None)
}

pub fn enumerate_filesystem_with_root_name(
    conn: &(impl SourceWriteAccess + ?Sized),
    source: &DataSourceId,
    fs: &dyn FileSystemReader,
    name: Option<&str>,
    progress: Option<&dyn Fn(u32)>,
) -> DbResult<EnumerationStats> {
    enumerate_filesystem_with_root_name_and_cancel(conn, source, fs, name, progress, None)
}

pub fn enumerate_filesystem_with_root_name_and_cancel(
    conn: &(impl SourceWriteAccess + ?Sized),
    source: &DataSourceId,
    fs: &dyn FileSystemReader,
    name: Option<&str>,
    progress: Option<&dyn Fn(u32)>,
    cancel: Option<&AtomicBool>,
) -> DbResult<EnumerationStats> {
    let store = persistence_source::runtime::open_store_for_write(conn)?
        .ok_or_else(|| DbError::System("Source detail storage is missing".into()))?;
    enumerate(
        conn,
        source,
        fs,
        (name, progress, cancel, None),
        (*store).clone(),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn enumerate_filesystem_with_root_name_and_cancel_with_catalog(
    conn: &(impl SourceWriteAccess + ?Sized),
    source: &DataSourceId,
    fs: &dyn FileSystemReader,
    name: Option<&str>,
    progress: Option<&dyn Fn(u32)>,
    cancel: Option<&AtomicBool>,
    deadline_unix_ms: Option<u64>,
    catalog: &persistence_source::runtime::ReadWriteSourceStorageHandle,
) -> DbResult<EnumerationStats> {
    enumerate(
        conn,
        source,
        fs,
        (name, progress, cancel, deadline_unix_ms),
        catalog.source_store().clone(),
    )
}

fn enumerate(
    conn: &(impl SourceWriteAccess + ?Sized),
    source: &DataSourceId,
    fs: &dyn FileSystemReader,
    options: EnumerationOptions<'_>,
    store: persistence_source::store::SourceStore,
) -> DbResult<EnumerationStats> {
    if persistence_source::control::identity::source_id(conn)?.as_deref() != Some(&source.0) {
        return Err(DbError::System(
            "Enumeration source identity mismatch".into(),
        ));
    }
    let (name, progress, cancel, deadline_unix_ms) = options;
    let root_node = fs.root()?;
    let parent = FileEntryId("root".into());
    let mut root = super::catalog_entry::child(
        source,
        &parent,
        &FileEntryId(uuid::Uuid::new_v4().to_string()),
        &root_node,
    );
    root.parent_id = None;
    root.path.clear();
    root.name = name.unwrap_or(&root_node.name).into();
    let database = conn
        .database_path()
        .ok_or_else(|| DbError::System("Catalog database has no path".into()))?;
    let workspace = database
        .as_path()
        .parent()
        .ok_or_else(|| DbError::System("Catalog workspace is missing".into()))?;
    let token = AtomicBool::new(false);
    let callback = |entries, _| {
        if let Some(progress) = progress {
            progress(catalog_walk::progress_percent(entries))
        }
    };
    let repository = persistence_source::store::CatalogRecordStore::from_source_store(store);
    let (_, stats) = catalog_walk::with_catalog_walk(
        WalkSettings {
            source,
            root: root.id.clone(),
            root_path: root_node.path,
            workspace,
            cancel: cancel.unwrap_or(&token),
            deadline_unix_ms,
            progress: Some(&callback),
        },
        WalkReader::Borrowed(fs),
        |walker| {
            repository
                .replace_subtree_streamed(
                    &source.0,
                    &persistence_source::repositories::file_repo::file_record(&root),
                    0,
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

#[cfg(test)]
#[path = "../../tests/unit/file_service/enumeration_batches.rs"]
mod tests;
