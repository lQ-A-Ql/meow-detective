use domain::structure::{RunKey, RunOwner, RunRequestEnvelope, RunState};
use rusqlite::{params, types::Type, OptionalExtension, Row};

use super::{
    storage, RunAttemptRecord, RunCreation, RunEvent, RunRecord, RunRegistration, RunRepoError,
    RunRepoResult, StructureRunRepo,
};

const RUN_COLUMNS: &str =
    "SELECT case_id, run_id, client_request_key, request_schema, request_sha256, request_json,
        engine_version, policy_version, job_id, state, current_attempt_id, owner_id,
        attempt_number, event_sequence FROM structure_runs";

impl<M: crate::CaseAccessMode> StructureRunRepo<'_, M> {
    pub fn create(&self, registration: &RunRegistration) -> RunRepoResult<RunCreation>
    where
        M: crate::CaseWriteMode,
    {
        if !self.conn.is_autocommit() {
            return self.create_in_transaction(registration);
        }
        let transaction = self.write()?;
        let created = self.create_in_transaction(registration)?;
        transaction.commit()?;
        Ok(created)
    }

    /// The caller commits admission and registration in the same write transaction.
    pub fn create_in_transaction(
        &self,
        registration: &RunRegistration,
    ) -> RunRepoResult<RunCreation>
    where
        M: crate::CaseWriteMode,
    {
        if self.conn.transaction_state(Some(rusqlite::MAIN_DB))?
            != rusqlite::TransactionState::Write
        {
            return Err(RunRepoError::Invalid(
                "registration requires a write transaction",
            ));
        }
        registration.validate()?;
        let payload = serde_json::to_string(&registration.request.payload)?;
        let owner = &registration.owner;
        if let Some(prior) =
            self.find_by_client_key(&owner.key.case_id, &registration.client_request_key)?
        {
            require_same_submission(&prior.registration, registration)?;
            return Ok(RunCreation {
                created: false,
                run: prior,
            });
        }
        if self.get(&owner.key)?.is_some() {
            return Err(RunRepoError::Conflict("run_id"));
        }
        self.require_job(registration)?;
        self.conn.execute(
            "INSERT INTO structure_runs (
                case_id, run_id, client_request_key, request_schema, request_sha256, request_json,
                engine_version, policy_version, job_id, state, current_attempt_id, owner_id,
                attempt_number
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,'queued',?10,?11,1)",
            params![
                owner.key.case_id,
                owner.key.run_id,
                registration.client_request_key,
                registration.request.schema,
                registration.request.request_sha256,
                payload,
                registration.engine_version,
                registration.policy_version,
                registration.job_id,
                owner.attempt_id,
                owner.owner_id,
            ],
        )?;
        self.insert_attempt(owner, 1)?;
        self.append_event(
            owner,
            &RunEvent::StateChanged {
                state: RunState::Queued,
            },
        )?;
        let run = self.get(&owner.key)?.ok_or(RunRepoError::NotFound)?;
        Ok(RunCreation { created: true, run })
    }

    pub fn get(&self, key: &RunKey) -> RunRepoResult<Option<RunRecord>> {
        key.validate()?;
        let record = self
            .conn
            .query_row(
                &format!("{RUN_COLUMNS} WHERE case_id=?1 AND run_id=?2"),
                params![key.case_id, key.run_id],
                read_run,
            )
            .optional()?;
        validate_record(record)
    }

    pub fn find_by_client_key(
        &self,
        case_id: &str,
        client_request_key: &str,
    ) -> RunRepoResult<Option<RunRecord>> {
        storage::label(case_id)?;
        storage::label(client_request_key)?;
        let record = self
            .conn
            .query_row(
                &format!("{RUN_COLUMNS} WHERE case_id=?1 AND client_request_key=?2"),
                params![case_id, client_request_key],
                read_run,
            )
            .optional()?;
        validate_record(record)
    }

    pub fn get_attempt(
        &self,
        key: &RunKey,
        attempt_id: &str,
    ) -> RunRepoResult<Option<RunAttemptRecord>> {
        key.validate()?;
        storage::label(attempt_id)?;
        let record = self
            .conn
            .query_row(
                "SELECT owner_id, attempt_number, state FROM structure_run_attempts
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3",
                params![key.case_id, key.run_id, attempt_id],
                |row| {
                    Ok(RunAttemptRecord {
                        owner: RunOwner {
                            key: key.clone(),
                            attempt_id: attempt_id.into(),
                            owner_id: row.get(0)?,
                        },
                        number: row.get(1)?,
                        state: decode(2, &row.get::<_, String>(2)?, true)?,
                    })
                },
            )
            .optional()?;
        if let Some(record) = &record {
            record.owner.validate()?;
        }
        Ok(record)
    }

    pub fn find_owner_by_activity_run_id(
        &self,
        case_id: &str,
        activity_run_id: &str,
    ) -> RunRepoResult<Option<RunOwner>> {
        storage::label(case_id)?;
        storage::label(activity_run_id)?;
        let owner = self
            .conn
            .query_row(
                "SELECT run_id,attempt_id,owner_id FROM structure_run_attempts
             WHERE case_id=?1 AND activity_run_id=?2",
                params![case_id, activity_run_id],
                |row| {
                    Ok(RunOwner {
                        key: RunKey {
                            case_id: case_id.into(),
                            run_id: row.get(0)?,
                        },
                        attempt_id: row.get(1)?,
                        owner_id: row.get(2)?,
                    })
                },
            )
            .optional()?;
        if let Some(owner) = &owner {
            owner.validate()?;
        }
        Ok(owner)
    }

    pub fn list_recoverable_runs(
        &self,
        case_id: &str,
        after_run_id: Option<&str>,
        limit: u16,
    ) -> RunRepoResult<Vec<RunRecord>> {
        storage::label(case_id)?;
        if let Some(after) = after_run_id {
            storage::label(after)?;
        }
        if limit == 0 || limit > 128 {
            return Err(RunRepoError::Limit("recovery page rows"));
        }
        let mut statement = self.conn.prepare(&format!(
            "{RUN_COLUMNS} WHERE case_id=?1 AND (?2 IS NULL OR run_id>?2)
             AND state IN ('queued','running','interrupted') ORDER BY run_id LIMIT ?3"
        ))?;
        let records = statement
            .query_map(params![case_id, after_run_id, limit], read_run)?
            .collect::<Result<Vec<_>, _>>()?;
        for record in &records {
            record.registration.validate()?;
        }
        Ok(records)
    }

    pub(super) fn insert_attempt(&self, owner: &RunOwner, number: u32) -> RunRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "INSERT INTO structure_run_attempts (
                case_id,run_id,attempt_id,owner_id,attempt_number,activity_run_id,state
             ) VALUES (?1,?2,?3,?4,?5,?6,'queued')",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                owner.owner_id,
                number,
                owner.activity_run_id()?,
            ],
        )?;
        Ok(())
    }

    fn require_job(&self, registration: &RunRegistration) -> RunRepoResult<()> {
        if let Some(job_id) = &registration.job_id {
            let belongs: bool = self.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM jobs WHERE id=?1 AND case_id=?2)",
                params![job_id, registration.owner.key.case_id],
                |row| row.get(0),
            )?;
            if !belongs {
                return Err(RunRepoError::Invalid(
                    "job belongs to another case or is missing",
                ));
            }
        }
        Ok(())
    }
}

fn require_same_submission(prior: &RunRegistration, next: &RunRegistration) -> RunRepoResult<()> {
    if prior.request != next.request
        || prior.engine_version != next.engine_version
        || prior.policy_version != next.policy_version
        || prior.job_id != next.job_id
    {
        return Err(RunRepoError::Conflict("client_request_key"));
    }
    Ok(())
}

fn validate_record(record: Option<RunRecord>) -> RunRepoResult<Option<RunRecord>> {
    if let Some(record) = &record {
        record.registration.validate()?;
    }
    Ok(record)
}

fn read_run(row: &Row<'_>) -> rusqlite::Result<RunRecord> {
    Ok(RunRecord {
        registration: RunRegistration {
            owner: RunOwner {
                key: RunKey {
                    case_id: row.get(0)?,
                    run_id: row.get(1)?,
                },
                attempt_id: row.get(10)?,
                owner_id: row.get(11)?,
            },
            client_request_key: row.get(2)?,
            request: RunRequestEnvelope {
                schema: row.get(3)?,
                request_sha256: row.get(4)?,
                payload: decode(5, &row.get::<_, String>(5)?, false)?,
            },
            engine_version: row.get(6)?,
            policy_version: row.get(7)?,
            job_id: row.get(8)?,
        },
        state: decode(9, &row.get::<_, String>(9)?, true)?,
        attempt_number: row.get(12)?,
        event_sequence: row.get(13)?,
    })
}

fn decode<T: serde::de::DeserializeOwned>(
    column: usize,
    value: &str,
    string_value: bool,
) -> rusqlite::Result<T> {
    let result = if string_value {
        serde_json::from_value(serde_json::Value::String(value.into()))
    } else {
        serde_json::from_str(value)
    };
    result.map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(column, Type::Text, Box::new(error))
    })
}
