use crate::{CaseReadAccess, CaseWriteAccess, DbResult};
use domain::DataSourceId;
use rusqlite::params;

use crate::repositories::processing_phase_repo::ProcessingPhase;

/// Invalid records used to probe each processing-ledger schema constraint.
#[derive(Clone, Copy)]
pub enum InvalidProcessingPhase {
    UnknownPhase,
    UnknownState,
    ZeroVersion,
    InvalidFingerprint,
    ArrayStatistics,
}

pub fn processing_phase_columns(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<Vec<String>> {
    let conn = crate::session::read_conn(session);
    let mut statement =
        conn.prepare("SELECT name FROM pragma_table_info('data_source_processing_phases')")?;
    let rows = statement.query_map([], |row| row.get(0))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn insert_invalid_processing_phase(
    session: &(impl CaseWriteAccess + ?Sized),
    source_id: &DataSourceId,
    invalid: InvalidProcessingPhase,
) -> DbResult<()> {
    let fingerprint = "a".repeat(64);
    let (phase, state, version, input, stats) = match invalid {
        InvalidProcessingPhase::UnknownPhase => {
            ("unknown", "pending", 1, fingerprint.as_str(), "{}")
        }
        InvalidProcessingPhase::UnknownState => {
            ("catalog", "unknown", 1, fingerprint.as_str(), "{}")
        }
        InvalidProcessingPhase::ZeroVersion => {
            ("catalog", "pending", 0, fingerprint.as_str(), "{}")
        }
        InvalidProcessingPhase::InvalidFingerprint => {
            ("catalog", "pending", 1, "not-a-fingerprint", "{}")
        }
        InvalidProcessingPhase::ArrayStatistics => {
            ("catalog", "pending", 1, fingerprint.as_str(), "[]")
        }
    };
    crate::session::write_conn(session).execute(
        "INSERT INTO data_source_processing_phases (
             data_source_id, phase, state, version, input_fingerprint, stats_json
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![source_id.0, phase, state, version, input, stats],
    )?;
    Ok(())
}

pub fn insert_default_processing_phase(
    session: &(impl CaseWriteAccess + ?Sized),
    source_id: &DataSourceId,
    fingerprint: &str,
) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "INSERT INTO data_source_processing_phases (
             data_source_id, phase, version, input_fingerprint
         ) VALUES (?1, 'catalog', 1, ?2)",
        params![source_id.0, fingerprint],
    )?;
    Ok(())
}

pub fn processing_phase_state_index_exists(
    session: &(impl CaseReadAccess + ?Sized),
) -> DbResult<bool> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master
             WHERE type = 'index' AND name = 'idx_data_source_processing_phases_state')",
        [],
        |row| row.get(0),
    )?)
}

pub fn expire_processing_phase_lease(
    session: &(impl CaseWriteAccess + ?Sized),
    source_id: &DataSourceId,
    phase: ProcessingPhase,
) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "UPDATE data_source_processing_phases
         SET lease_expires_at = datetime('now', '-1 second')
         WHERE data_source_id = ?1 AND phase = ?2",
        params![source_id.0, phase.as_str()],
    )?;
    Ok(())
}

pub fn delete_processing_phase_source(
    session: &(impl CaseWriteAccess + ?Sized),
    source_id: &DataSourceId,
) -> DbResult<()> {
    crate::session::write_conn(session)
        .execute("DELETE FROM data_sources WHERE id = ?1", [&source_id.0])?;
    Ok(())
}

pub fn processing_phase_row_count(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<u32> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT COUNT(*) FROM data_source_processing_phases",
        [],
        |row| row.get(0),
    )?)
}
