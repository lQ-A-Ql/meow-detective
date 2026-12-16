//! Named report publication observations and fault scenarios.

use crate::{CaseReadAccess, CaseWriteAccess, DbResult};
use domain::evidence_lineage::AssertionSemanticVersion;
use std::sync::{
    atomic::{AtomicU64, AtomicUsize, Ordering},
    Arc, Mutex,
};

pub fn report_facts(
    session: &(impl CaseReadAccess + ?Sized),
    report_id: &str,
) -> DbResult<Vec<AssertionSemanticVersion>> {
    let connection = crate::session::read_conn(session);
    let mut statement = connection.prepare(
        "SELECT version_json FROM provenance_assertion_versions
         WHERE json_extract(version_json,'$.definition.subject.reportId')=?1
         ORDER BY ledger_sequence",
    )?;
    let rows = statement.query_map([report_id], |row| row.get::<_, String>(0))?;
    rows.map(|row| {
        let json = row?;
        serde_json::from_str(&json).map_err(|error| crate::DbError::System(error.to_string()))
    })
    .collect()
}

pub fn document_facts(
    session: &(impl CaseReadAccess + ?Sized),
) -> DbResult<Vec<AssertionSemanticVersion>> {
    let connection = crate::session::read_conn(session);
    let mut statement = connection.prepare(
        "SELECT version_json FROM provenance_assertion_versions
         WHERE json_extract(version_json,'$.definition.predicate')='report-document'",
    )?;
    let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
    rows.map(|row| {
        let json = row?;
        serde_json::from_str(&json).map_err(|error| crate::DbError::System(error.to_string()))
    })
    .collect()
}

pub fn assertion_count(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<u64> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT count(*) FROM provenance_assertion_versions",
        [],
        |row| row.get(0),
    )?)
}

pub fn generation_audit_count(
    session: &(impl CaseReadAccess + ?Sized),
    report_id: Option<&str>,
) -> DbResult<u64> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT count(*) FROM audit_log
         WHERE action='report.generate' AND (?1 IS NULL OR resource_id=?1)",
        [report_id],
        |row| row.get(0),
    )?)
}

/// Observe every table affected by atomic report lineage publication.
pub fn publication_counts(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<[u64; 7]> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT
         (SELECT count(*) FROM provenance_assertion_versions),
         (SELECT count(*) FROM provenance_assertion_heads),
         (SELECT count(*) FROM provenance_assertion_head_history),
         (SELECT count(*) FROM lineage_evidence_refs),
         (SELECT count(*) FROM evidence_support_links),
         (SELECT count(*) FROM audit_log),
         (SELECT count(*) FROM forensic_ledger)",
        [],
        |row| {
            Ok([
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
            ])
        },
    )?)
}

pub fn reject_completion(session: &(impl CaseWriteAccess + ?Sized)) -> DbResult<()> {
    crate::session::write_conn(session).execute_batch(
        "CREATE TRIGGER reject_report_completion BEFORE UPDATE OF status ON reports
         WHEN NEW.status='completed'
         BEGIN SELECT RAISE(ABORT,'report publication rejected'); END;",
    )?;
    Ok(())
}

pub fn observe_view_input_reads(
    session: &mut crate::CaseWriteSession,
) -> DbResult<Arc<AtomicUsize>> {
    let count = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&count);
    session.test_connection_mut().authorizer(Some(
        move |context: rusqlite::hooks::AuthContext<'_>| {
            if matches!(
                context.action,
                rusqlite::hooks::AuthAction::Read {
                    table_name: "structure_view_inputs",
                    ..
                }
            ) {
                observed.fetch_add(1, Ordering::Relaxed);
            }
            rusqlite::hooks::Authorization::Allow
        },
    ))?;
    Ok(count)
}

pub fn observe_publication_work(session: &mut crate::CaseWriteSession) -> DbResult<Arc<AtomicU64>> {
    let count = Arc::new(AtomicU64::new(0));
    let observed = Arc::clone(&count);
    session.test_connection_mut().progress_handler(
        1,
        Some(move || {
            observed.fetch_add(1, Ordering::Relaxed);
            false
        }),
    )?;
    Ok(count)
}

pub fn stop_observing_publication_work(session: &mut crate::CaseWriteSession) -> DbResult<()> {
    session
        .test_connection_mut()
        .progress_handler(0, None::<fn() -> bool>)?;
    Ok(())
}

pub fn reject_analysis_confirmation(
    session: &(impl CaseWriteAccess + ?Sized),
) -> DbResult<Arc<Mutex<Option<String>>>> {
    let captured = Arc::new(Mutex::new(None));
    let observed = Arc::clone(&captured);
    let connection = crate::session::write_conn(session);
    connection.create_scalar_function(
        "record_unconfirmed_report_receipt",
        1,
        rusqlite::functions::FunctionFlags::SQLITE_UTF8,
        move |context| {
            *observed.lock().unwrap() = Some(context.get::<String>(0)?);
            Ok(0i64)
        },
    )?;
    connection.execute_batch(
        "CREATE TEMP TRIGGER reject_report_analysis_confirmation
         BEFORE INSERT ON source_capability
         WHEN NEW.capability='artifacts' AND NEW.result_receipt_id IS NOT NULL
         BEGIN SELECT record_unconfirmed_report_receipt(NEW.result_receipt_id);
         SELECT RAISE(ABORT, 'report analysis confirmation rejected'); END;",
    )?;
    Ok(captured)
}

pub fn allow_analysis_confirmation(session: &(impl CaseWriteAccess + ?Sized)) -> DbResult<()> {
    crate::session::write_conn(session)
        .execute_batch("DROP TRIGGER reject_report_analysis_confirmation")?;
    Ok(())
}

#[derive(Clone, Copy)]
pub enum ProcessExitPhase {
    AfterRender,
    AfterFilePublish,
    DuringCompletion,
    AfterCompletion,
}

pub fn exit_during_publication(
    session: &(impl CaseWriteAccess + ?Sized),
    phase: ProcessExitPhase,
    code: i32,
) -> DbResult<()> {
    let connection = crate::session::write_conn(session);
    connection.create_scalar_function(
        "end_report_process",
        0,
        rusqlite::functions::FunctionFlags::SQLITE_UTF8,
        move |_| -> rusqlite::Result<i64> { std::process::exit(code) },
    )?;
    let trigger = match phase {
        ProcessExitPhase::AfterRender => "CREATE TEMP TRIGGER exit_report AFTER UPDATE ON reports WHEN NEW.progress=90 BEGIN SELECT end_report_process(); END;",
        ProcessExitPhase::AfterFilePublish => "CREATE TEMP TRIGGER exit_report BEFORE INSERT ON provenance_assertion_versions WHEN json_extract(NEW.version_json,'$.definition.subject.kind')='report' BEGIN SELECT end_report_process(); END;",
        ProcessExitPhase::DuringCompletion => "CREATE TEMP TRIGGER exit_report AFTER UPDATE ON reports WHEN NEW.status='completed' BEGIN SELECT end_report_process(); END;",
        ProcessExitPhase::AfterCompletion => return Ok(()),
    };
    connection.execute_batch(trigger)?;
    Ok(())
}

/// Create the Chrome history evidence used by report paging acceptance tests.
pub fn write_chrome_history(path: &std::path::Path, count: usize) -> DbResult<()> {
    let mut database = rusqlite::Connection::open(path)?;
    database.execute_batch(
        "CREATE TABLE urls(id INTEGER PRIMARY KEY,url TEXT,title TEXT,visit_count INTEGER,last_visit_time INTEGER);
         CREATE TABLE visits(id INTEGER PRIMARY KEY,url INTEGER,visit_time INTEGER);",
    )?;
    let tx = database.transaction()?;
    for index in 1..=count {
        let timestamp = 13_348_540_800_000_000i64 + index as i64;
        tx.execute(
            "INSERT INTO urls VALUES(?1,?2,'report visit',1,?3)",
            rusqlite::params![
                index as i64,
                format!("https://report.example/{index}"),
                timestamp
            ],
        )?;
        tx.execute(
            "INSERT INTO visits VALUES(?1,?1,?2)",
            rusqlite::params![index as i64, timestamp],
        )?;
    }
    tx.commit()?;
    Ok(())
}
