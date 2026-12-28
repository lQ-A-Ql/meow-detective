//! Query-local source sessions. A borrowed session cannot outlive an eviction.
use std::{collections::BTreeMap, num::NonZeroUsize, path::Path};

use domain::{structure::RevisionReadLease, CaseId, DataSourceId};
use lru::LruCache;
use persistence_source::SourceReadSession;
use persistence_sqlite::{repositories::DataSourceStorage, CaseReadAccess, CaseReadView, DbError};
use source_kernel::source_db::{self, ReadySourceError};

const SESSION_LIMIT: NonZeroUsize = NonZeroUsize::new(4).unwrap();

pub(crate) struct QuerySources<'a> {
    case: CaseReadView<'a>,
    root: &'a Path,
    id: &'a CaseId,
    version: (i64, u64),
    registrations: BTreeMap<String, (DataSourceStorage, RevisionReadLease)>,
    sessions: LruCache<String, SourceReadSession>,
}

impl<'a> QuerySources<'a> {
    pub(crate) fn new(
        case: &'a (impl CaseReadAccess + ?Sized),
        root: &'a Path,
        id: &'a CaseId,
    ) -> Result<Self, ReadySourceError> {
        let version = crate::result_query::database_version(case)?;
        let registrations = source_db::ready_data_sources(case, id)?
            .into_iter()
            .map(|(source, storage)| {
                let lease = RevisionReadLease::acquire_generation(&id.0, &source.id.0);
                (source.id.0, (storage, lease))
            })
            .collect();
        Ok(Self {
            case: case.read(),
            root,
            id,
            version,
            registrations,
            sessions: LruCache::new(SESSION_LIMIT),
        })
    }

    pub(crate) fn ids(&self) -> Vec<DataSourceId> {
        self.registrations
            .keys()
            .cloned()
            .map(DataSourceId)
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn resident_sessions(&self) -> usize {
        self.sessions.len()
    }

    pub(crate) fn get(&mut self, id: &str) -> Result<&SourceReadSession, ReadySourceError> {
        let (_, lease) = self
            .registrations
            .get(id)
            .ok_or_else(|| ReadySourceError::NotFound {
                case_id: self.id.0.clone(),
                data_source_id: id.to_owned(),
            })?;
        if !lease.is_current() {
            return Err(DbError::SourceRevisionChanged.into());
        }
        // Evict before opening a replacement so the limit holds even during a miss.
        if self.sessions.len() == SESSION_LIMIT.get() && !self.sessions.contains(id) {
            self.sessions.pop_lru();
        }
        self.sessions.try_get_or_insert_ref(id, || {
            let source = source_db::open_ready_source_read_only_by_id(
                &self.case,
                self.root,
                self.id,
                &DataSourceId(id.to_owned()),
            )?;
            Ok(source.connection)
        })
    }

    pub(crate) fn require_current(&self) -> Result<(), ReadySourceError> {
        let version = crate::result_query::database_version(&self.case)?;
        if self.version != version {
            let ready = source_db::ready_data_sources(&self.case, self.id)?;
            if ready.len() != self.registrations.len()
                || ready.iter().any(|(source, storage)| {
                    self.registrations
                        .get(&source.id.0)
                        .is_none_or(|(old, _)| old != storage)
                })
                || version != crate::result_query::database_version(&self.case)?
            {
                return Err(DbError::SourceRevisionChanged.into());
            }
        }
        if self
            .registrations
            .values()
            .any(|(_, lease)| !lease.is_current())
        {
            return Err(DbError::SourceRevisionChanged.into());
        }
        Ok(())
    }
}
