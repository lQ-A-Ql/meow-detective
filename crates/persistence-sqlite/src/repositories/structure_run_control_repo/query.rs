use std::collections::BTreeSet;

use domain::structure::{RunKey, RunOwner, RunState};
use rusqlite::{params, OptionalExtension, Row};

use super::{
    model::label, RunControlError, RunControlResult, RunControlScope, RunControlSnapshot,
    RunRetryIntent, StructureRunControlRepo, MAX_CONTROL_TARGETS,
};

const RETRY_COLUMNS: &str = "SELECT attempt_id,owner_id,previous_attempt_id,previous_owner_id,
    previous_state,client_request_key,scope_json FROM structure_run_retry_intents";

const CURRENT_OWNER: &str = "SELECT 1 FROM structure_runs AS run
    JOIN structure_run_attempts AS attempt ON attempt.case_id=run.case_id
        AND attempt.run_id=run.run_id AND attempt.attempt_id=run.current_attempt_id
    WHERE run.case_id=?1 AND run.run_id=?2 AND run.current_attempt_id=?3
        AND run.owner_id=?4 AND attempt.owner_id=?4
        AND attempt.state=run.state AND attempt.attempt_number=run.attempt_number";

// One SQLite statement gives the scheduler a coherent owner, retry and cancellation
// view without starting a separate transaction on every coordinator turn.
static CONTROL_SNAPSHOT: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    format!(
        "SELECT r.attempt_id,r.owner_id,r.previous_attempt_id,r.previous_owner_id,
            r.previous_state,r.client_request_key,r.scope_json,
            (SELECT json_group_array(json_array(target_id,scope_kind)) FROM (
                SELECT target_id,scope_kind FROM structure_run_cancellations
                WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND owner_id=?4 LIMIT ?5))
         FROM ({CURRENT_OWNER}) AS current
         LEFT JOIN structure_run_retry_intents AS r
            ON r.case_id=?1 AND r.run_id=?2 AND r.attempt_id=?3"
    )
});

impl<M: crate::CaseAccessMode> StructureRunControlRepo<'_, M> {
    pub fn snapshot(&self, owner: &RunOwner) -> RunControlResult<RunControlSnapshot> {
        owner
            .validate()
            .map_err(|_| RunControlError::InvalidScope)?;
        let (intent, cancellation) = self
            .conn
            .prepare_cached(&CONTROL_SNAPSHOT)?
            .query_row(
                params![
                    owner.key.case_id,
                    owner.key.run_id,
                    owner.attempt_id,
                    owner.owner_id,
                    MAX_CONTROL_TARGETS + 2
                ],
                |row| {
                    let intent = match row.get_ref(0)? {
                        rusqlite::types::ValueRef::Null => None,
                        _ => Some(read_intent(&owner.key, row)?),
                    };
                    Ok((intent, row.get::<_, String>(7)?))
                },
            )
            .optional()?
            .ok_or(RunControlError::LostOwner)?;
        let intent = intent.map(validate_intent).transpose()?;
        if intent.as_ref().is_some_and(|intent| intent.next != *owner) {
            return Err(RunControlError::LostOwner);
        }
        let entries =
            serde_json::from_str(&cancellation).map_err(|_| RunControlError::InvalidRecord)?;
        Ok(RunControlSnapshot {
            selection: intent.as_ref().map(|intent| intent.scope.clone()),
            cancellation: Self::cancellation_scope(entries)?,
            // Regeneration has a durable intent, but must start from the original
            // submission rather than inheriting an unreadable attempt's outputs.
            retry_from: intent
                .filter(|intent| intent.previous_state != RunState::Succeeded)
                .map(|intent| intent.previous),
        })
    }

    pub fn selection(&self, owner: &RunOwner) -> RunControlResult<Option<RunControlScope>> {
        Ok(self.snapshot(owner)?.selection)
    }

    pub(super) fn require_current_owner(&self, owner: &RunOwner) -> RunControlResult<()> {
        owner
            .validate()
            .map_err(|_| RunControlError::InvalidScope)?;
        let current: bool = self
            .conn
            .prepare_cached(&format!("SELECT EXISTS({CURRENT_OWNER})"))?
            .query_row(
                params![
                    owner.key.case_id,
                    owner.key.run_id,
                    owner.attempt_id,
                    owner.owner_id
                ],
                |row| row.get(0),
            )?;
        if !current {
            return Err(RunControlError::LostOwner);
        }
        Ok(())
    }

    pub fn retry_intent(&self, owner: &RunOwner) -> RunControlResult<Option<RunRetryIntent>> {
        owner
            .validate()
            .map_err(|_| RunControlError::InvalidScope)?;
        let intent = self
            .conn
            .prepare_cached(&format!(
                "{RETRY_COLUMNS} WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3"
            ))?
            .query_row(
                params![owner.key.case_id, owner.key.run_id, owner.attempt_id],
                |row| read_intent(&owner.key, row),
            )
            .optional()?
            .map(validate_intent)
            .transpose()?;
        if intent.as_ref().is_some_and(|intent| intent.next != *owner) {
            return Err(RunControlError::LostOwner);
        }
        Ok(intent)
    }

    pub fn find_retry(
        &self,
        key: &RunKey,
        client_request_key: &str,
    ) -> RunControlResult<Option<RunRetryIntent>> {
        key.validate().map_err(|_| RunControlError::InvalidScope)?;
        label(client_request_key)?;
        self.conn
            .query_row(
                &format!(
                    "{RETRY_COLUMNS} WHERE case_id=?1 AND run_id=?2 AND client_request_key=?3"
                ),
                params![key.case_id, key.run_id, client_request_key],
                |row| read_intent(key, row),
            )
            .optional()?
            .map(validate_intent)
            .transpose()
    }

    pub fn cancellation(&self, owner: &RunOwner) -> RunControlResult<Option<RunControlScope>> {
        let mut statement = self.conn.prepare_cached(
            "SELECT target_id,scope_kind FROM structure_run_cancellations
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND owner_id=?4
             ORDER BY target_id LIMIT ?5",
        )?;
        let entries = statement
            .query_map(
                params![
                    owner.key.case_id,
                    owner.key.run_id,
                    owner.attempt_id,
                    owner.owner_id,
                    MAX_CONTROL_TARGETS + 2
                ],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            )?
            .collect::<Result<Vec<_>, _>>()?;
        Self::cancellation_scope(entries)
    }

    fn cancellation_scope(
        entries: Vec<(String, String)>,
    ) -> RunControlResult<Option<RunControlScope>> {
        let mut target_ids = BTreeSet::new();
        let mut run = false;
        for (id, kind) in entries {
            match kind.as_str() {
                "run" if id.is_empty() => run = true,
                "target" => {
                    label(&id)?;
                    target_ids.insert(id);
                }
                _ => return Err(RunControlError::InvalidRecord),
            }
        }
        if target_ids.len() > MAX_CONTROL_TARGETS {
            return Err(RunControlError::Limit);
        }
        let scope = if run {
            Some(RunControlScope::Run)
        } else if target_ids.is_empty() {
            None
        } else {
            Some(RunControlScope::Targets { target_ids })
        };
        if let Some(scope) = &scope {
            scope.validate()?;
        }
        Ok(scope)
    }
}

fn read_intent(key: &RunKey, row: &Row<'_>) -> rusqlite::Result<RunRetryIntent> {
    let previous_state: String = row.get(4)?;
    let scope: String = row.get(6)?;
    let decode = |column, error| {
        rusqlite::Error::FromSqlConversionFailure(
            column,
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    };
    Ok(RunRetryIntent {
        previous: RunOwner {
            key: key.clone(),
            attempt_id: row.get(2)?,
            owner_id: row.get(3)?,
        },
        previous_state: serde_json::from_value(serde_json::Value::String(previous_state))
            .map_err(|error| decode(4, error))?,
        next: RunOwner {
            key: key.clone(),
            attempt_id: row.get(0)?,
            owner_id: row.get(1)?,
        },
        scope: serde_json::from_str(&scope).map_err(|error| decode(6, error))?,
        client_request_key: row.get(5)?,
    })
}

fn validate_intent(intent: RunRetryIntent) -> RunControlResult<RunRetryIntent> {
    intent
        .previous
        .validate()
        .and_then(|()| intent.next.validate())
        .map_err(|_| RunControlError::InvalidRecord)?;
    label(&intent.client_request_key)?;
    intent.scope.validate()?;
    if !(intent.previous_state.allows_retry()
        || intent.previous_state == RunState::Succeeded && intent.scope == RunControlScope::Run)
        || intent.previous.key != intent.next.key
        || intent.previous.attempt_id == intent.next.attempt_id
    {
        return Err(RunControlError::InvalidRecord);
    }
    Ok(intent)
}
