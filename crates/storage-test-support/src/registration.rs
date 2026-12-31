use domain::{
    structure::{SourceRevisionContent, SourceRevisionRef},
    CaseMeta, DataSource,
};
use persistence_sqlite::{
    repositories::{CaseRepo, DataSourceRepo, DataSourceStorage, SourceRevisionRepo},
    CaseWriteSession, DbResult,
};

/// Register a case, its first source and the observed revision atomically.
pub fn register_source(
    session: &mut CaseWriteSession,
    case: &CaseMeta,
    source: &DataSource,
    storage: &DataSourceStorage,
    content: &SourceRevisionContent,
) -> DbResult<SourceRevisionRef> {
    session.with_immediate_tx(|transaction| {
        CaseRepo::new(transaction).create(case)?;
        DataSourceRepo::new(transaction).insert_with_storage(&case.id, source, storage)?;
        SourceRevisionRepo::new(transaction).bind(&case.id.0, &source.id.0, content, true)
    })
}
