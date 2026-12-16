//! Controlled missing-result metadata for Run-local recovery regressions.

use crate::{session::write_conn, CaseReadAccess, CaseWriteAccess, DbError, DbResult};
use domain::structure::RunOwner;
use rusqlite::params;

pub struct RemovedRunCheckpoint {
    owner: RunOwner,
    work_key: String,
    checkpoint_id: String,
    payload: String,
    sequence: i64,
}

pub fn remove_run_output_checkpoint(
    session: &(impl CaseWriteAccess + ?Sized),
    owner: &RunOwner,
) -> DbResult<RemovedRunCheckpoint> {
    let connection = write_conn(session);
    let (work_key, checkpoint_id, payload, sequence) = connection.query_row(
        "SELECT checkpoint.work_key,checkpoint.checkpoint_id,checkpoint.checkpoint_json,
                checkpoint.event_sequence
         FROM structure_run_activity_checkpoints AS checkpoint
         JOIN structure_run_activity_links AS link ON link.case_id=checkpoint.case_id
             AND link.run_id=checkpoint.run_id AND link.attempt_id=checkpoint.attempt_id
             AND link.work_key=checkpoint.work_key
         JOIN structure_activities AS activity ON activity.case_id=link.case_id
             AND activity.run_id=link.activity_run_id AND activity.work_key=link.work_key
         WHERE checkpoint.case_id=?1 AND checkpoint.run_id=?2 AND checkpoint.attempt_id=?3
             AND activity.output_receipt=checkpoint.checkpoint_id
             AND json_extract(checkpoint.checkpoint_json,'$.nativeKind')='catalog'
         ORDER BY checkpoint.work_key LIMIT 1",
        params![owner.key.case_id, owner.key.run_id, owner.attempt_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )?;
    let removed = RemovedRunCheckpoint {
        owner: owner.clone(),
        work_key,
        checkpoint_id,
        payload,
        sequence,
    };
    let count = connection.execute(
        "DELETE FROM structure_run_activity_checkpoints
         WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND work_key=?4 AND checkpoint_id=?5",
        params![
            owner.key.case_id,
            owner.key.run_id,
            owner.attempt_id,
            removed.work_key,
            removed.checkpoint_id
        ],
    )?;
    if count != 1 {
        return Err(DbError::System(
            "fixture output checkpoint was not removed".into(),
        ));
    }
    Ok(removed)
}

impl RemovedRunCheckpoint {
    pub fn restore(self, session: &(impl CaseWriteAccess + ?Sized)) -> DbResult<()> {
        let connection = write_conn(session);
        connection.execute(
            "INSERT INTO structure_run_activity_checkpoints
             (case_id,run_id,attempt_id,work_key,checkpoint_id,checkpoint_json,event_sequence)
             VALUES(?1,?2,?3,?4,?5,?6,?7)",
            params![
                self.owner.key.case_id,
                self.owner.key.run_id,
                self.owner.attempt_id,
                self.work_key,
                self.checkpoint_id,
                self.payload,
                self.sequence
            ],
        )?;
        Ok(())
    }
}

pub fn reject_run_recovery_write(session: &(impl CaseWriteAccess + ?Sized)) -> DbResult<()> {
    write_conn(session).execute_batch(
        "CREATE TEMP TRIGGER reject_owned_recovery BEFORE UPDATE ON structure_run_attempts
         BEGIN SELECT RAISE(ABORT,'fixture recovery write failure'); END;",
    )?;
    Ok(())
}

pub fn run_job_binding_count(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<(u64, u64)> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT (SELECT COUNT(*) FROM structure_runs),(SELECT COUNT(*) FROM jobs)",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?)
}

/// Retain a real prepared result while simulating controlled metadata damage.
pub struct SavedRunOutcome {
    owner: RunOwner,
    schema: String,
    json: String,
    digest: String,
}

#[derive(Clone, Copy)]
pub enum RunOutcomeFault {
    Schema,
    Digest,
    Json,
}

pub fn corrupt_run_outcome(
    session: &(impl CaseWriteAccess + ?Sized),
    owner: &RunOwner,
    fault: RunOutcomeFault,
) -> DbResult<SavedRunOutcome> {
    let connection = write_conn(session);
    let saved = connection.query_row(
        "SELECT summary_schema,summary_json,summary_sha256 FROM structure_run_attempt_outcomes
         WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND owner_id=?4",
        params![
            owner.key.case_id,
            owner.key.run_id,
            owner.attempt_id,
            owner.owner_id
        ],
        |row| {
            Ok(SavedRunOutcome {
                owner: owner.clone(),
                schema: row.get(0)?,
                json: row.get(1)?,
                digest: row.get(2)?,
            })
        },
    )?;
    let changed_json = match fault {
        RunOutcomeFault::Digest => format!("{}\n", saved.json),
        RunOutcomeFault::Json => "{\"counts\":\"invalid-counts-shape\"}".into(),
        RunOutcomeFault::Schema => saved.json.clone(),
    };
    let json_digest = {
        use sha2::{Digest, Sha256};
        hex::encode(Sha256::digest(changed_json.as_bytes()))
    };
    let schema = if matches!(fault, RunOutcomeFault::Schema) {
        "unknown-schema"
    } else {
        &saved.schema
    };
    let digest = if matches!(fault, RunOutcomeFault::Json) {
        &json_digest
    } else {
        &saved.digest
    };
    let json = &changed_json;
    connection.execute(
        "UPDATE structure_run_attempt_outcomes SET summary_schema=?5,summary_json=?6,summary_sha256=?7
         WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND owner_id=?4",
        params![owner.key.case_id,owner.key.run_id,owner.attempt_id,owner.owner_id,schema,json,digest],
    )?;
    Ok(saved)
}

impl SavedRunOutcome {
    pub fn restore(self, session: &(impl CaseWriteAccess + ?Sized)) -> DbResult<()> {
        write_conn(session).execute(
            "UPDATE structure_run_attempt_outcomes SET summary_schema=?5,summary_json=?6,summary_sha256=?7
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND owner_id=?4",
            params![self.owner.key.case_id,self.owner.key.run_id,self.owner.attempt_id,
                self.owner.owner_id,self.schema,self.json,self.digest],
        )?;
        Ok(())
    }
}

pub fn allow_job_completion(session: &(impl CaseWriteAccess + ?Sized)) -> DbResult<()> {
    write_conn(session)
        .execute_batch("DROP TRIGGER IF EXISTS temp.reject_import_job_completion;")?;
    Ok(())
}

/// An existing execution resume remains distinct from publication recovery.
pub fn seed_execution_resume_request(
    session: &(impl CaseWriteAccess + ?Sized),
    owner: &RunOwner,
    request_key: &str,
) -> DbResult<()> {
    write_conn(session).execute(
        "INSERT INTO structure_run_resume_requests
         (case_id,run_id,attempt_id,owner_id,client_request_key)
         VALUES(?1,?2,?3,?4,?5)",
        params![
            owner.key.case_id,
            owner.key.run_id,
            owner.attempt_id,
            owner.owner_id,
            request_key
        ],
    )?;
    Ok(())
}
