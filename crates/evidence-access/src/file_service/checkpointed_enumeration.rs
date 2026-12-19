use super::{
    catalog_walk::{BatchReservation, CatalogBatch},
    EnumerationStats,
};
use domain::{FileEntry, FileEntryId};
use evidence_core::{FileSystemReader, FsNode};
use infrastructure::constants::FILE_INSERT_BATCH_SIZE;
use persistence_source::repositories::CatalogFileRepo;
use persistence_source::repositories::FileRepo;
use persistence_source::SourceWriteAccess;
use persistence_sqlite::{DbError, DbResult};
use source_kernel::resources::{current_pool, ResourceError, ResourcePool};
use std::sync::atomic::AtomicBool;

// Amortize WAL commits while bounding both row count and long-path heap usage.
const CATALOG_COMMIT_BATCH_ROWS: usize = FILE_INSERT_BATCH_SIZE * 8;
const CATALOG_COMMIT_BATCH_BYTES: usize = 16 * 1024 * 1024;

pub fn replace_placeholder_root_checkpointed(
    conn: &(impl SourceWriteAccess + ?Sized),
    placeholder_id: &FileEntryId,
    fs: &dyn FileSystemReader,
    root_name_override: Option<&str>,
    progress_fn: Option<&dyn Fn(u32)>,
    cancel_token: &AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> DbResult<EnumerationStats> {
    let root = fs.root()?;
    super::catalog_walk::check_control(cancel_token, deadline_unix_ms)?;
    let root_entry = promote_root(
        conn,
        placeholder_id,
        &root,
        root_name_override.unwrap_or(&root.name),
    )?;
    let partition_index = FileRepo::new(conn)
        .find_partition_index_by_id(placeholder_id)?
        .ok_or_else(|| {
            DbError::System(format!(
                "Partition placeholder '{}' is missing partition_index",
                placeholder_id.0
            ))
        })?;

    let database = conn
        .database_path()
        .ok_or_else(|| DbError::System("Catalog database path is missing".into()))?;
    let workspace = database
        .as_path()
        .parent()
        .ok_or_else(|| DbError::System("Catalog workspace is missing".into()))?;
    let mut writer = CatalogBatchWriter::new(partition_index);
    let (_, stats) = super::catalog_walk::with_catalog_walk(
        super::catalog_walk::WalkSettings {
            source: &root_entry.data_source_id,
            root: root_entry.id,
            root_path: root.path,
            workspace,
            cancel: cancel_token,
            deadline_unix_ms,
            progress: None,
        },
        super::catalog_walk::WalkReader::Borrowed(fs),
        |walker| {
            while let Some(entries) = walker.next_batch()? {
                writer.extend(conn, entries, cancel_token, deadline_unix_ms, progress_fn)?;
            }
            writer.finish(conn, cancel_token, deadline_unix_ms, progress_fn)
        },
    )?;
    Ok(stats)
}

fn promote_root(
    conn: &(impl SourceWriteAccess + ?Sized),
    placeholder_id: &FileEntryId,
    root: &FsNode,
    root_name: &str,
) -> DbResult<FileEntry> {
    CatalogFileRepo::new(conn).update_root_with(placeholder_id, |entry| {
        entry.path = String::new();
        entry.name = root_name.to_string();
        entry.entry_type = domain::EntryType::Directory;
        entry.size = None;
        entry.ext = None;
        entry.deleted = false;
        entry.hidden = root.hidden;
        entry.system = root.system;
        entry.encrypted = root.encrypted;
        entry.created_at = root.created_at;
        entry.modified_at = root.modified_at;
        entry.accessed_at = root.accessed_at;
        entry.changed_at = root.changed_at;
        entry.hash_sha256 = None;
    })
}

fn enumeration_progress(processed: u64) -> u32 {
    super::catalog_walk::progress_percent(processed)
}

struct CatalogBatchWriter {
    batch: Vec<FileEntry>,
    batch_bytes: usize,
    reservation: BatchReservation,
    pool: ResourcePool,
    partition_index: usize,
    committed: u64,
}

impl CatalogBatchWriter {
    fn new(partition_index: usize) -> Self {
        Self {
            batch: Vec::new(),
            batch_bytes: 0,
            reservation: BatchReservation::default(),
            pool: current_pool(),
            partition_index,
            committed: 0,
        }
    }

    fn extend(
        &mut self,
        conn: &(impl SourceWriteAccess + ?Sized),
        entries: CatalogBatch,
        cancel_token: &AtomicBool,
        deadline_unix_ms: Option<u64>,
        progress_fn: Option<&dyn Fn(u32)>,
    ) -> DbResult<()> {
        for entry in entries {
            super::catalog_walk::check_control(cancel_token, deadline_unix_ms)?;
            let entry_bytes =
                entry_string_bytes(&entry).saturating_add(std::mem::size_of::<FileEntry>());
            if !self.batch.is_empty()
                && (self.batch.len() >= CATALOG_COMMIT_BATCH_ROWS
                    || self.batch_bytes.saturating_add(entry_bytes) > CATALOG_COMMIT_BATCH_BYTES)
            {
                self.flush(conn, cancel_token, deadline_unix_ms, progress_fn)?;
            }
            match self.admit(&entry) {
                Ok(()) => {}
                Err(ResourceError::Busy | ResourceError::Limit { .. })
                    if !self.batch.is_empty() =>
                {
                    self.flush(conn, cancel_token, deadline_unix_ms, progress_fn)?;
                    self.admit(&entry).map_err(ResourceError::into_io)?;
                }
                Err(error) => return Err(error.into_io().into()),
            }
            self.batch.push(entry);
            self.batch_bytes = self.batch_bytes.saturating_add(entry_bytes);
            if self.batch.len() >= CATALOG_COMMIT_BATCH_ROWS
                || self.batch_bytes >= CATALOG_COMMIT_BATCH_BYTES
            {
                self.flush(conn, cancel_token, deadline_unix_ms, progress_fn)?;
            }
        }
        Ok(())
    }

    fn admit(&mut self, entry: &FileEntry) -> Result<(), ResourceError> {
        let cap = self.batch.capacity();
        let slots = if self.batch.len() == cap {
            cap.saturating_mul(2).clamp(1, CATALOG_COMMIT_BATCH_ROWS)
        } else {
            cap
        };
        self.reservation.grow(
            &self.pool,
            (slots - cap)
                .saturating_mul(std::mem::size_of::<FileEntry>())
                .saturating_add(entry_string_bytes(entry)),
        )?;
        if slots > cap {
            self.batch.reserve_exact(slots - self.batch.len());
        }
        Ok(())
    }

    fn finish(
        &mut self,
        conn: &(impl SourceWriteAccess + ?Sized),
        cancel_token: &AtomicBool,
        deadline_unix_ms: Option<u64>,
        progress_fn: Option<&dyn Fn(u32)>,
    ) -> DbResult<()> {
        super::catalog_walk::check_control(cancel_token, deadline_unix_ms)?;
        self.flush(conn, cancel_token, deadline_unix_ms, None)?;
        if let Some(progress) = progress_fn {
            progress(100);
        }
        super::catalog_walk::check_control(cancel_token, deadline_unix_ms)
    }

    fn flush(
        &mut self,
        conn: &(impl SourceWriteAccess + ?Sized),
        cancel_token: &AtomicBool,
        deadline_unix_ms: Option<u64>,
        progress_fn: Option<&dyn Fn(u32)>,
    ) -> DbResult<()> {
        if self.batch.is_empty() {
            return Ok(());
        }
        super::catalog_walk::check_control(cancel_token, deadline_unix_ms)?;
        CatalogFileRepo::new(conn)
            .insert_batch_with_partition_index(&self.batch, self.partition_index)?;
        self.committed = self.committed.saturating_add(self.batch.len() as u64);
        self.batch = Vec::new();
        self.reservation = BatchReservation::default();
        self.batch_bytes = 0;
        if let Some(progress) = progress_fn {
            progress(enumeration_progress(self.committed));
        }
        super::catalog_walk::check_control(cancel_token, deadline_unix_ms)
    }
}

fn entry_string_bytes(entry: &FileEntry) -> usize {
    entry
        .id
        .0
        .capacity()
        .saturating_add(
            entry
                .parent_id
                .as_ref()
                .map_or(0, |parent| parent.0.capacity()),
        )
        .saturating_add(entry.data_source_id.0.capacity())
        .saturating_add(entry.path.capacity())
        .saturating_add(entry.name.capacity())
        .saturating_add(entry.ext.as_ref().map_or(0, String::capacity))
        .saturating_add(entry.hash_sha256.as_ref().map_or(0, String::capacity))
}

#[cfg(test)]
#[path = "../../tests/unit/file_service/checkpointed_enumeration.rs"]
mod tests;
