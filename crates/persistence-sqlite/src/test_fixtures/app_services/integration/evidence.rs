//! Named evidence-task and content-publication assertions.

use crate::{CaseReadAccess, CaseWriteSession, DbResult};

pub fn evidence_task_count(session: &impl CaseReadAccess) -> DbResult<u64> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT COUNT(*) FROM evidence_tasks",
        [],
        |row| row.get(0),
    )?)
}

pub fn completed_evidence_task_count(session: &impl CaseReadAccess) -> DbResult<u64> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT COUNT(*) FROM evidence_tasks WHERE state='completed'",
        [],
        |row| row.get(0),
    )?)
}

pub fn evidence_task_state(session: &impl CaseReadAccess) -> DbResult<String> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT state FROM evidence_tasks",
        [],
        |row| row.get(0),
    )?)
}

pub fn evidence_digest_count(session: &impl CaseReadAccess) -> DbResult<u64> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT COUNT(*) FROM evidence_digests",
        [],
        |row| row.get(0),
    )?)
}

pub fn content_index_checkpoint(
    session: &impl CaseReadAccess,
    source_id: &str,
) -> DbResult<crate::repositories::ContentIndexCheckpoint> {
    let fingerprint: String = crate::session::read_conn(session).query_row(
        "SELECT fingerprint FROM content_index_checkpoints WHERE data_source_id=?1",
        [source_id],
        |row| row.get(0),
    )?;
    crate::repositories::ContentIndexRepo::new(session)
        .checkpoint(&fingerprint)?
        .ok_or_else(|| crate::DbError::System("fixture content checkpoint is missing".into()))
}

pub fn sealed_unpublished_content_generation(session: &impl CaseReadAccess) -> DbResult<String> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT index_generation FROM content_index_checkpoints WHERE sealed=1 AND published=0",
        [],
        |row| row.get(0),
    )?)
}

pub fn published_content_generation(session: &impl CaseReadAccess) -> DbResult<String> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT index_generation FROM content_index_checkpoints WHERE published=1",
        [],
        |row| row.get(0),
    )?)
}

pub fn exit_before_content_publication(session: &CaseWriteSession, exit_code: i32) -> DbResult<()> {
    let conn = crate::session::write_conn(session);
    conn.create_scalar_function(
        "exit_content_publication",
        0,
        rusqlite::functions::FunctionFlags::SQLITE_UTF8,
        move |_| -> rusqlite::Result<i64> { std::process::exit(exit_code) },
    )?;
    conn.execute_batch("CREATE TEMP TRIGGER exit_content BEFORE UPDATE ON content_index_checkpoints WHEN NEW.published=1 BEGIN SELECT exit_content_publication(); END;")?;
    Ok(())
}
