use super::super::{EvidenceLineageRepo, LineageRepoResult};
use super::Registration;
use std::rc::Rc;

const MAX_CACHED_REGISTRATIONS: usize = 256;

pub(in super::super) struct RegistrationCache {
    case: String,
    source: Option<(String, u64)>,
    through: u64,
    changes: u64,
    data_version: u64,
    entries: Rc<Vec<Registration>>,
}

impl<M: crate::CaseAccessMode> EvidenceLineageRepo<'_, M> {
    pub(in super::super) fn cached_archives(
        &self,
        case: &str,
        through: u64,
    ) -> LineageRepoResult<Rc<Vec<Registration>>> {
        self.cached_archives_in_scope(case, None, through)
    }

    pub(super) fn cached_archives_in_scope(
        &self,
        case: &str,
        source: Option<(&str, u64)>,
        through: u64,
    ) -> LineageRepoResult<Rc<Vec<Registration>>> {
        let changes = self.conn.total_changes();
        let data_version = self
            .conn
            .pragma_query_value(None, "data_version", |row| row.get(0))?;
        if let Some(cache) = self.registrations.borrow().as_ref() {
            if cache.case == case
                && cache.source.as_ref().map(|(id, rev)| (id.as_str(), *rev)) == source
                && cache.through == through
                && cache.changes == changes
                && cache.data_version == data_version
            {
                return Ok(Rc::clone(&cache.entries));
            }
        }
        let entries = Rc::new(self.archives_in_scope(case, source, through)?);
        self.registrations
            .replace(
                (entries.len() <= MAX_CACHED_REGISTRATIONS).then(|| RegistrationCache {
                    case: case.to_owned(),
                    source: source.map(|(id, rev)| (id.to_owned(), rev)),
                    through,
                    changes,
                    data_version,
                    entries: Rc::clone(&entries),
                }),
            );
        Ok(entries)
    }
}
