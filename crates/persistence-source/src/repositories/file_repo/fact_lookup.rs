use std::collections::HashSet;

use domain::FileEntry;
use persistence_fjall::{CatalogRecordStore, FjallStorageError};
use persistence_sqlite::{DbError, DbResult};

use super::FileRepo;

const PAGE_SIZE: usize = 512;

enum FactLookup<'a> {
    ExactName(&'a str),
    NamePrefix(&'a str),
    PathPrefix(&'a str),
}

enum QueryStatus {
    Done,
    MissingIndex,
}

impl<M: crate::session::SourceAccessMode> FileRepo<'_, M> {
    /// Locate fact candidate files through the Fjall fact indexes, falling back
    /// to `visit_all` when an older/synthetic catalog lacks the fact index marker.
    pub fn find_fact_candidates_or_visit_all(
        &self,
        source: &str,
        exact_names: &[&str],
        name_prefixes: &[&str],
        path_prefixes: &[&str],
        max_matches: usize,
        mut filter: impl FnMut(&FileEntry) -> bool,
    ) -> DbResult<Vec<FileEntry>> {
        let Some(owner) = crate::detail::source_id_raw(self.conn)? else {
            return Err(DbError::System("source identity is missing".into()));
        };
        if owner != source {
            return Err(DbError::System("source catalog owner mismatch".into()));
        }
        let store = crate::runtime::require_source_store_from_access_raw(&self.access)?;
        let catalog = CatalogRecordStore::from_source_store((*store).clone());
        let snapshot = catalog.read_snapshot();
        let queries = exact_names
            .iter()
            .copied()
            .map(FactLookup::ExactName)
            .chain(name_prefixes.iter().copied().map(FactLookup::NamePrefix))
            .chain(path_prefixes.iter().copied().map(FactLookup::PathPrefix));
        let mut entries = Vec::new();
        let mut seen = HashSet::new();
        for query in queries {
            match collect_query(
                &catalog,
                &snapshot,
                source,
                query,
                max_matches,
                &mut filter,
                &mut seen,
                &mut entries,
            )? {
                QueryStatus::Done => {}
                QueryStatus::MissingIndex => {
                    return self.visit_fact_candidates_fallback(source, max_matches, filter);
                }
            }
        }
        entries.sort_by(|left, right| left.path.cmp(&right.path).then(left.id.0.cmp(&right.id.0)));
        Ok(entries)
    }

    fn visit_fact_candidates_fallback(
        &self,
        source: &str,
        max_matches: usize,
        mut filter: impl FnMut(&FileEntry) -> bool,
    ) -> DbResult<Vec<FileEntry>> {
        let mut entries = Vec::new();
        self.visit_all(Some(source), |entry| {
            if filter(&entry) {
                if entries.len() >= max_matches {
                    return Err(DbError::System(
                        "catalog fact candidate bound exceeded".into(),
                    ));
                }
                entries.push(entry);
            }
            Ok(())
        })?;
        entries.sort_by(|left, right| left.path.cmp(&right.path).then(left.id.0.cmp(&right.id.0)));
        Ok(entries)
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_query(
    catalog: &CatalogRecordStore,
    snapshot: &persistence_fjall::SourceReadSnapshot,
    source: &str,
    query: FactLookup<'_>,
    max_matches: usize,
    filter: &mut impl FnMut(&FileEntry) -> bool,
    seen: &mut HashSet<String>,
    entries: &mut Vec<FileEntry>,
) -> DbResult<QueryStatus> {
    let mut cursor = None;
    loop {
        persistence_sqlite::ensure_active()?;
        let result = match query {
            FactLookup::ExactName(name) => {
                catalog.facts_by_name(snapshot, source, name, true, cursor.as_deref(), PAGE_SIZE)
            }
            FactLookup::NamePrefix(prefix) => catalog.facts_by_name(
                snapshot,
                source,
                prefix,
                false,
                cursor.as_deref(),
                PAGE_SIZE,
            ),
            FactLookup::PathPrefix(prefix) => {
                catalog.facts_by_path_prefix(snapshot, source, prefix, cursor.as_deref(), PAGE_SIZE)
            }
        };
        let page = match result {
            Ok(page) => page,
            Err(FjallStorageError::CatalogIndexCorrupt) => return Ok(QueryStatus::MissingIndex),
            Err(error) => return Err(DbError::System(error.to_string())),
        };
        for record in page.records {
            if record.data_source_id != source {
                return Err(DbError::System("source catalog owner mismatch".into()));
            }
            let entry = crate::detail::file_entry(record);
            if filter(&entry) && seen.insert(entry.id.0.clone()) {
                if entries.len() >= max_matches {
                    return Err(DbError::System(
                        "catalog fact candidate bound exceeded".into(),
                    ));
                }
                entries.push(entry);
            }
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            return Ok(QueryStatus::Done);
        }
    }
}
