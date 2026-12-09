use super::{AnalysisServiceError, FileEntry};
use persistence_source::fjall::{
    CatalogEntryType, CatalogRecordStore, FileEntryRecord, ScanDirection,
};
use rusqlite::Connection;

pub(super) fn collect_file_entries_from_fjall(
    conn: &Connection,
) -> Result<Vec<FileEntry>, AnalysisServiceError> {
    let mut entries = Vec::new();
    visit_file_entries_from_fjall(conn, |entry| {
        entries.push(entry);
        Ok(())
    })?;
    Ok(entries)
}

pub(super) fn visit_file_entries_from_fjall(
    conn: &Connection,
    mut visit: impl FnMut(FileEntry) -> Result<(), AnalysisServiceError>,
) -> Result<(), AnalysisServiceError> {
    visit_catalog_records_from_fjall(conn, |record| {
        if record.entry_type == CatalogEntryType::File {
            visit(persistence_source::repositories::file_repo::file_entry(
                record,
            ))?;
        }
        Ok(())
    })
}

pub(crate) fn visit_catalog_records_from_fjall(
    conn: &Connection,
    mut visit: impl FnMut(FileEntryRecord) -> Result<(), AnalysisServiceError>,
) -> Result<(), AnalysisServiceError> {
    let store = persistence_source::runtime::open_store(conn)?.ok_or_else(|| {
        AnalysisServiceError::InvalidInput("source detail storage is missing".into())
    })?;
    let owner = persistence_source::control::identity::source_id(conn)?
        .ok_or_else(|| AnalysisServiceError::InvalidInput("source identity is missing".into()))?;
    let catalog = CatalogRecordStore::from_source_store((*store).clone());
    let snapshot = catalog.read_snapshot();
    let mut cursor = None;
    loop {
        persistence_sqlite::read_operation::ensure_active()?;
        let page = catalog
            .list_all(
                &snapshot,
                &owner,
                cursor.as_deref(),
                ScanDirection::Forward,
                512,
            )
            .map_err(|error| AnalysisServiceError::Other(error.to_string()))?;
        for record in page.records {
            visit(record)?;
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            return Ok(());
        }
    }
}
