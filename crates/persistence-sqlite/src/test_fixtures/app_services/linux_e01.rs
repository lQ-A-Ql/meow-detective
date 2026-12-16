//! Typed case setup for the private Linux E01 regression.

use crate::{
    repositories::{
        case_repo::CaseRepo,
        datasource_repo::{DataSourceRepo, DataSourceStorage},
        source_revision_repo::SourceRevisionRepo,
    },
    CaseWriteSession, DbResult,
};
use domain::{
    structure::{SourceRevisionContent, SourceRevisionRef},
    CaseMeta, DataSource,
};

/// Register the Linux regression source with explicit storage and observed identity.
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
