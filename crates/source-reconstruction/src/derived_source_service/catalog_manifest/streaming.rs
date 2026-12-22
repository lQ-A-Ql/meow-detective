use domain::DataSource;
use persistence_source::store::CatalogRecordStore;

use super::CatalogAccumulator;
use crate::derived_source_service::{
    DerivedSourceError, DerivedSourceResult, MaterializedRbdSource,
};

const PAGE_ROWS: usize = 512;

pub(super) fn summarize(
    connection: &(impl persistence_source::SourceReadAccess + ?Sized),
    data_source: DataSource,
) -> DerivedSourceResult<MaterializedRbdSource> {
    let owner = persistence_source::control::source_id(connection)?;
    if owner.as_deref() != Some(data_source.id.0.as_str()) {
        return Err(DerivedSourceError::InconsistentState(
            "catalog summary source owner mismatch".into(),
        ));
    }
    let store = persistence_source::runtime::require_source_store(connection)?;
    let catalog = CatalogRecordStore::from_read_handle(&store);
    let snapshot = catalog.read_snapshot();
    let mut after = None;
    let mut accumulator = CatalogAccumulator::default();
    loop {
        persistence_sqlite::ensure_active()?;
        let page = catalog
            .list_by_id(&snapshot, &data_source.id.0, after.as_deref(), PAGE_ROWS)
            .map_err(storage_error)?;
        if page.records.is_empty() && page.next_cursor.is_some() {
            return Err(DerivedSourceError::InconsistentState(
                "catalog summary cursor did not advance".into(),
            ));
        }
        for entry in page.records {
            if after
                .as_ref()
                .is_some_and(|previous: &String| previous >= &entry.id)
            {
                return Err(DerivedSourceError::InconsistentState(
                    "catalog summary id order is invalid".into(),
                ));
            }
            after = Some(entry.id.clone());
            accumulator.push(entry);
        }
        if page.next_cursor.is_none() {
            return Ok(accumulator.into_summary(data_source));
        }
    }
}

fn storage_error(error: persistence_source::store::StorageError) -> DerivedSourceError {
    DerivedSourceError::Database(persistence_sqlite::DbError::System(error.to_string()))
}
