use domain::structure::{RunKey, RunOwner};
use rusqlite::{params, OptionalExtension};
use serde_json::Value;

use super::{storage, RunRepoError, RunRepoResult, StructureRunRepo};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunCapabilityProducer {
    pub work_key: String,
    pub checkpoint_id: String,
    pub event_sequence: u64,
    pub capability: Value,
}

impl<M: crate::CaseAccessMode> StructureRunRepo<'_, M> {
    pub fn capability_producer(
        &self,
        key: &RunKey,
        attempt_id: &str,
        capability_id: &str,
    ) -> RunRepoResult<Option<RunCapabilityProducer>> {
        key.validate()?;
        storage::label(attempt_id)?;
        storage::label(capability_id)?;
        self.conn
            .query_row(
                "SELECT work_key,checkpoint_id,event_sequence,capability_json
             FROM structure_run_capabilities
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND capability_id=?4",
                params![key.case_id, key.run_id, attempt_id, capability_id],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get::<_, String>(3)?,
                    ))
                },
            )
            .optional()?
            .map(|(work_key, checkpoint_id, event_sequence, json)| {
                Ok(RunCapabilityProducer {
                    work_key,
                    checkpoint_id,
                    event_sequence,
                    capability: serde_json::from_str(&json)?,
                })
            })
            .transpose()
    }

    pub(super) fn index_capabilities(
        &self,
        owner: &RunOwner,
        work_key: &str,
        checkpoint_id: &str,
        event_sequence: u64,
        json: &str,
    ) -> RunRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        let conflicted: bool = self.conn.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM json_each(?4,'$.capabilities') AS entry
                CROSS JOIN structure_run_capabilities AS prior
                WHERE prior.case_id=?1
                    AND prior.run_id=?2 AND prior.attempt_id=?3
                    AND prior.capability_id=json_extract(entry.value,'$.capability.id')
                    AND prior.capability_json<>json(entry.value)
             )",
            params![owner.key.case_id, owner.key.run_id, owner.attempt_id, json],
            |row| row.get(0),
        )?;
        if conflicted {
            return Err(RunRepoError::Conflict("capability identity"));
        }
        self.conn.execute(
            "INSERT OR IGNORE INTO structure_run_capabilities
                (case_id,run_id,attempt_id,capability_id,work_key,checkpoint_id,
                 event_sequence,scope_id,view_id,kind,capability_json)
             SELECT ?1,?2,?3,json_extract(entry.value,'$.capability.id'),?4,?5,?6,
                json_extract(entry.value,'$.scopeId'),json_extract(entry.value,'$.capability.viewId'),
                json_extract(entry.value,'$.capability.kind'),json(entry.value)
             FROM json_each(?7,'$.capabilities') AS entry",
            params![owner.key.case_id, owner.key.run_id, owner.attempt_id,
                work_key, checkpoint_id, event_sequence, json],
        )?;
        self.conn.execute(
            "INSERT OR IGNORE INTO structure_run_capability_roles
                (case_id,run_id,attempt_id,scope_id,kind,native_role,capability_id)
             SELECT ?1,?2,?3,capability.scope_id,capability.kind,role.value,capability.capability_id
             FROM json_each(?4,'$.capabilities') AS entry
             CROSS JOIN structure_run_capabilities AS capability
             CROSS JOIN json_each(capability.capability_json,'$.nativeRoles') AS role
             WHERE capability.case_id=?1 AND capability.run_id=?2 AND capability.attempt_id=?3
                AND capability.capability_id=json_extract(entry.value,'$.capability.id')",
            params![owner.key.case_id, owner.key.run_id, owner.attempt_id, json],
        )?;
        Ok(())
    }
}
