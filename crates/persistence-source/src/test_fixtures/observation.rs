//! Owner-local observation of source-scope metadata reads for opt-in tests.
use crate::SourceReadSession;
use persistence_sqlite::DbResult;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

#[derive(Default)]
struct Counters {
    metadata: AtomicUsize,
    versions: AtomicUsize,
    tables: AtomicUsize,
}

#[derive(Debug, Default)]
pub struct SourceScopeQueryCounts {
    pub metadata_reads: usize,
    pub data_version_reads: usize,
    pub table_reads: usize,
}

#[derive(Clone, Default)]
pub struct SourceScopeQueryObserver(Arc<Counters>);
impl SourceScopeQueryObserver {
    pub fn take(&self) -> SourceScopeQueryCounts {
        SourceScopeQueryCounts {
            metadata_reads: self.0.metadata.swap(0, Ordering::AcqRel),
            data_version_reads: self.0.versions.swap(0, Ordering::AcqRel),
            table_reads: self.0.tables.swap(0, Ordering::AcqRel),
        }
    }
}

pub fn attach_source_scope_query_observer(
    session: &mut SourceReadSession,
) -> DbResult<SourceScopeQueryObserver> {
    use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
    let observer = SourceScopeQueryObserver::default();
    let counts = Arc::clone(&observer.0);
    session
        .test_connection_mut()
        .authorizer(Some(move |context: AuthContext<'_>| {
            match context.action {
                AuthAction::Read { table_name, .. } => {
                    counts.tables.fetch_add(1, Ordering::AcqRel);
                    if table_name == "source_meta" || table_name == "data_sources" {
                        counts.metadata.fetch_add(1, Ordering::AcqRel);
                    }
                }
                AuthAction::Pragma { pragma_name, .. }
                    if pragma_name.eq_ignore_ascii_case("data_version") =>
                {
                    counts.versions.fetch_add(1, Ordering::AcqRel);
                }
                _ => {}
            }
            Authorization::Allow
        }))?;
    Ok(observer)
}
