use persistence_fjall::CatalogRecordStore;
use persistence_sqlite::{DbError, DbResult};

pub(super) fn partition_index_from_access(
    access: &(impl crate::session::SourceReadAccess + ?Sized),
    record_id: &str,
) -> DbResult<Option<usize>> {
    let conn = crate::session::read_conn(access);
    let Some(store) = crate::runtime::open_store_from_access_raw(access)? else {
        return Ok(None);
    };
    let repository = CatalogRecordStore::from_source_store((*store).clone());
    let owner = super::source_id_raw(conn)?
        .ok_or_else(|| DbError::System("source identity is missing".into()))?;
    repository
        .get(&repository.read_snapshot(), &owner, record_id)
        .map_err(|error| DbError::System(error.to_string()))?
        .and_then(|record| record.partition_index)
        .map(|index| {
            usize::try_from(index)
                .map_err(|_| DbError::System("partition index exceeds platform range".into()))
        })
        .transpose()
}
