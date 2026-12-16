use domain::Artifact;
use persistence_fjall::{ArtifactRecordStore, SourceReadSnapshot, SourceStore};
use persistence_sqlite::connection::DbResult;
use rusqlite::Connection;
use std::{ops::Deref, sync::Arc};
mod analysis_outputs;
mod carving;
mod persistence;
mod visit_sources;
mod visiting;
pub use super::record_mapping::artifact_record;
pub(crate) use visiting::decode as decode_fjall_artifact;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactSortKey {
    pub created_at: String,
    pub artifact_id: String,
}

#[derive(Debug, Clone)]
pub struct ArtifactCursorRow {
    pub artifact: Artifact,
    pub sort_key: ArtifactSortKey,
}

pub struct ArtifactRepo<'a, M: crate::session::SourceAccessMode = crate::session::ReadOnly> {
    conn: &'a Connection,
    access: crate::session::SourceReadView<'a>,
    _mode: std::marker::PhantomData<M>,
    read: Option<(
        &'a crate::runtime::ReadOnlySourceStorageHandle,
        &'a SourceReadSnapshot,
    )>,
}

enum SnapshotRef<'a> {
    Borrowed(&'a SourceReadSnapshot),
    Local(SourceReadSnapshot),
}

impl Deref for SnapshotRef<'_> {
    type Target = SourceReadSnapshot;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Borrowed(snapshot) => snapshot,
            Self::Local(snapshot) => snapshot,
        }
    }
}

pub(crate) const MAX_ARTIFACT_QUERY_ROWS: usize = 100_000;
const MAX_ARTIFACT_PAGE_SIZE: u32 = 1_024;

fn push_bounded<T>(rows: &mut Vec<T>, row: T) -> DbResult<()> {
    if rows.len() >= MAX_ARTIFACT_QUERY_ROWS {
        return Err(persistence_sqlite::DbError::System(
            "artifact query exceeds the bounded row limit".into(),
        ));
    }
    rows.push(row);
    Ok(())
}

impl<'a> ArtifactRepo<'a, crate::session::ReadOnly> {
    pub fn read_only(access: &'a (impl crate::session::SourceReadAccess + ?Sized)) -> Self {
        Self::from_view(access.read())
    }
}

impl<'a> ArtifactRepo<'a, crate::session::ReadOnly> {
    pub fn count_store_snapshot(
        store: &persistence_fjall::SourceReadHandle,
        snapshot: &SourceReadSnapshot,
    ) -> DbResult<u64> {
        ArtifactRecordStore::from_read_handle(store)
            .count(snapshot, None)
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))
    }

    pub fn from_snapshot(
        access: &'a (impl crate::session::SourceReadAccess + ?Sized),
        store: &'a crate::runtime::ReadOnlySourceStorageHandle,
        snapshot: &'a SourceReadSnapshot,
    ) -> Self {
        Self {
            conn: crate::session::read_conn(access),
            access: access.read(),
            _mode: std::marker::PhantomData,
            read: Some((store, snapshot)),
        }
    }

    pub fn from_read_view(access: crate::session::SourceReadView<'a>) -> Self {
        Self::from_view(access)
    }
}

impl<'a, M: crate::session::SourceAccessMode> ArtifactRepo<'a, M> {
    pub fn new(access: &'a (impl crate::session::SourceReadAccess<Mode = M> + ?Sized)) -> Self {
        Self::from_view(access.read())
    }

    fn from_view(access: crate::session::SourceReadView<'a>) -> Self {
        Self {
            conn: access.into_connection(),
            access,
            _mode: std::marker::PhantomData,
            read: None,
        }
    }

    pub(crate) fn new_raw(conn: &'a Connection) -> Self {
        Self {
            conn,
            access: crate::session::SourceReadRef::new(conn),
            _mode: std::marker::PhantomData,
            read: None,
        }
    }

    fn open_store(&self) -> DbResult<Option<Arc<SourceStore>>> {
        match self.read {
            Some((store, _)) => Ok(Some(Arc::new(store.store().clone()))),
            None => crate::runtime::open_store_from_access_raw(&self.access),
        }
    }

    fn snapshot(&self, repository: &ArtifactRecordStore) -> SnapshotRef<'_> {
        self.read.map_or_else(
            || SnapshotRef::Local(repository.read_snapshot()),
            |(_, snapshot)| SnapshotRef::Borrowed(snapshot),
        )
    }

    pub fn list_by_family(&self, family: Option<&str>) -> DbResult<Vec<Artifact>> {
        if crate::detail::source_id_raw(self.conn)?.is_none() {
            return Err(persistence_sqlite::DbError::System(
                "source identity is missing".into(),
            ));
        }
        let mut artifacts = Vec::new();
        self.visit_by_family(family, |artifact| push_bounded(&mut artifacts, artifact))?;
        Ok(artifacts)
    }

    pub fn list_by_family_created_window(
        &self,
        family: &str,
        offset: u64,
        limit: u32,
    ) -> DbResult<Vec<Artifact>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let requested = offset.checked_add(u64::from(limit)).ok_or_else(|| {
            persistence_sqlite::DbError::System("artifact page range overflowed".into())
        })?;
        let mut after = None;
        let mut skipped = 0u64;
        let mut artifacts = Vec::with_capacity(limit as usize);
        loop {
            let remaining = requested.saturating_sub(skipped + artifacts.len() as u64);
            if remaining == 0 {
                return Ok(artifacts);
            }
            let page_limit = remaining.min(u64::from(MAX_ARTIFACT_PAGE_SIZE)) as u32;
            let page = self.list_by_family_after(Some(family), after.as_ref(), page_limit)?;
            let page_len = page.len();
            for row in page {
                after = Some(row.sort_key);
                if skipped < offset {
                    skipped = skipped.saturating_add(1);
                    continue;
                }
                if artifacts.len() >= limit as usize {
                    return Ok(artifacts);
                }
                artifacts.push(row.artifact);
            }
            if page_len < page_limit as usize {
                return Ok(artifacts);
            }
        }
    }

    pub fn list_by_family_after(
        &self,
        family: Option<&str>,
        after: Option<&ArtifactSortKey>,
        limit: u32,
    ) -> DbResult<Vec<ArtifactCursorRow>> {
        if limit > MAX_ARTIFACT_PAGE_SIZE {
            return Err(persistence_sqlite::DbError::System(
                "artifact page exceeds the bounded page limit".into(),
            ));
        }
        if let Some(store) = self.open_store()? {
            let source_id = crate::detail::source_id_raw(self.conn)?.ok_or_else(|| {
                persistence_sqlite::DbError::System("source identity is missing".into())
            })?;
            let repository =
                persistence_fjall::ArtifactRecordStore::from_source_store((*store).clone());
            let snapshot = self.snapshot(&repository);
            let page = repository
                .list_by_created_order(
                    &snapshot,
                    &source_id,
                    family,
                    after.map(|key| (key.created_at.as_str(), key.artifact_id.as_str())),
                    limit as usize,
                )
                .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            return page
                .records
                .into_iter()
                .map(|record| {
                    let artifact = visiting::decode(record)?;
                    let created_at = artifact.created_at.to_rfc3339();
                    let artifact_id = artifact.id.0.clone();
                    Ok(ArtifactCursorRow {
                        artifact,
                        sort_key: ArtifactSortKey {
                            created_at,
                            artifact_id,
                        },
                    })
                })
                .collect();
        }
        Err(persistence_sqlite::DbError::System(
            "source detail storage is missing".into(),
        ))
    }

    pub fn cursor_revision(&self) -> DbResult<u64> {
        if let Some(store) = self.open_store()? {
            let repository =
                persistence_fjall::ArtifactRecordStore::from_source_store((*store).clone());
            let snapshot = self.snapshot(&repository);
            return repository
                .cursor_revision(&snapshot)
                .map_err(|error| persistence_sqlite::DbError::System(error.to_string()));
        }
        Err(persistence_sqlite::DbError::System(
            "source detail storage is missing".into(),
        ))
    }

    pub fn count_for_family(&self, family: Option<&str>) -> DbResult<u64> {
        if let Some(store) = self.open_store()? {
            let source_id = crate::detail::source_id_raw(self.conn)?.ok_or_else(|| {
                persistence_sqlite::DbError::System("source identity is missing".into())
            })?;
            let repository =
                persistence_fjall::ArtifactRecordStore::from_source_store((*store).clone());
            let snapshot = self.snapshot(&repository);
            return family.map_or_else(
                || {
                    repository
                        .count(&snapshot, Some(&source_id))
                        .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))
                },
                |family| {
                    repository
                        .count_by_type(&snapshot, &source_id, family)
                        .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))
                },
            );
        }
        Err(persistence_sqlite::DbError::System(
            "source detail storage is missing".into(),
        ))
    }

    pub fn families(&self) -> DbResult<Vec<String>> {
        if crate::detail::source_id_raw(self.conn)?.is_none() {
            return Err(persistence_sqlite::DbError::System(
                "source identity is missing".into(),
            ));
        }
        Ok(self
            .artifact_type_counts()?
            .into_iter()
            .map(|(family, _)| family)
            .collect())
    }

    pub fn count(&self) -> DbResult<u64> {
        if let Some(store) = self.open_store()? {
            let repository =
                persistence_fjall::ArtifactRecordStore::from_source_store((*store).clone());
            let snapshot = self.snapshot(&repository);
            return repository
                .count(&snapshot, None)
                .map_err(|error| persistence_sqlite::DbError::System(error.to_string()));
        }
        Err(persistence_sqlite::DbError::System(
            "source detail storage is missing".into(),
        ))
    }

    pub fn count_by_family(&self) -> DbResult<Vec<(String, u64)>> {
        if crate::detail::source_id_raw(self.conn)?.is_none() {
            return Err(persistence_sqlite::DbError::System(
                "source identity is missing".into(),
            ));
        }
        self.artifact_type_counts()
    }

    fn artifact_type_counts(&self) -> DbResult<Vec<(String, u64)>> {
        let store = self.open_store()?.ok_or_else(|| {
            persistence_sqlite::DbError::System("source detail storage is missing".into())
        })?;
        let source_id = crate::detail::source_id_raw(self.conn)?.ok_or_else(|| {
            persistence_sqlite::DbError::System("source identity is missing".into())
        })?;
        let repository =
            persistence_fjall::ArtifactRecordStore::from_source_store((*store).clone());
        let snapshot = self.snapshot(&repository);
        let counts = repository
            .type_counts(&snapshot, &source_id)
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
        if counts.len() > MAX_ARTIFACT_QUERY_ROWS {
            return Err(persistence_sqlite::DbError::System(
                "artifact family query exceeds the bounded row limit".into(),
            ));
        }
        Ok(counts)
    }

    pub fn find_by_id(&self, artifact_id: &str) -> DbResult<Option<Artifact>> {
        if let Some(store) = self.open_store()? {
            let source_id = crate::detail::source_id_raw(self.conn)?.ok_or_else(|| {
                persistence_sqlite::DbError::System("source identity is missing".into())
            })?;
            let repository =
                persistence_fjall::ArtifactRecordStore::from_source_store((*store).clone());
            let snapshot = self.snapshot(&repository);
            return repository
                .get(&snapshot, &source_id, artifact_id)
                .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?
                .map(visiting::decode)
                .transpose();
        }
        Err(persistence_sqlite::DbError::System(
            "source detail storage is missing".into(),
        ))
    }
}

#[cfg(test)]
#[path = "../../tests/unit/repositories/artifact_repo.rs"]
mod tests;
