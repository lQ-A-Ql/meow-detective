use domain::{structure::SourceRevisionRef, CaseId, DataSource};
use persistence_sqlite::{
    repositories::{DataSourceRepo, SourceRevisionRepo},
    CaseWriteSession, CaseWriteTx, DbError,
};

pub(super) fn bind_source<E: From<DbError>>(
    conn: &mut CaseWriteSession,
    case_id: &CaseId,
    source: &DataSource,
    new_storage_kind: Option<&str>,
    inputs: &[SourceRevisionRef],
    bind_version: impl FnOnce(&CaseWriteTx<'_>) -> Result<(), E>,
) -> Result<(), E> {
    conn.with_immediate_tx(|tx| {
        if let Some(kind) = new_storage_kind {
            DataSourceRepo::new(tx).insert_with_storage(
                case_id,
                source,
                &persistence_source::control::source_storage(
                    &source.id.0,
                    Some("linux"),
                    Some(kind.into()),
                ),
            )?;
        }
        SourceRevisionRepo::new(tx).bind_inputs(&case_id.0, &source.id.0, inputs)?;
        bind_version(tx)
    })
}
