use std::collections::BTreeSet;

use domain::structure::{ActivityState, RunOwner, RunState};
use rusqlite::{params, OptionalExtension};

use super::super::structure_activity_repo::StructureActivityRepo;
use super::{
    definitions, storage, RunActivityRegistration, RunActivityUpdate, RunEvent, RunRepoError,
    RunRepoResult, StructureRunRepo,
};

impl<M: crate::CaseAccessMode> StructureRunRepo<'_, M> {
    pub fn register_activities(
        &self,
        owner: &RunOwner,
        registrations: &[RunActivityRegistration],
    ) -> RunRepoResult<usize>
    where
        M: crate::CaseWriteMode,
    {
        let transaction = self.write()?;
        let inserted = self.register_activities_in_transaction(owner, registrations)?;
        transaction.commit()?;
        Ok(inserted)
    }

    pub fn register_activities_in_transaction(
        &self,
        owner: &RunOwner,
        registrations: &[RunActivityRegistration],
    ) -> RunRepoResult<usize>
    where
        M: crate::CaseWriteMode,
    {
        self.require_transaction()?;
        owner.validate()?;
        validate_batch(registrations)?;
        let json = registrations
            .iter()
            .map(|registration| definitions::validate(owner, registration))
            .collect::<RunRepoResult<Vec<_>>>()?;
        if json.iter().map(String::len).sum::<usize>() > storage::MAX_REGISTRATION_BYTES {
            return Err(RunRepoError::Limit("activity registration bytes"));
        }
        self.require_owner(owner, RunState::Running)?;
        let mut new_definitions = BTreeSet::new();
        let mut inserted = 0;
        for (registration, json) in registrations.iter().zip(&json) {
            if self.store_definition(owner, registration, json)? {
                new_definitions.insert(registration.activity.work_key.clone());
            }
            inserted += usize::from(self.link_activity(owner, registration)?);
        }
        for registration in registrations {
            self.require_dependency_links(owner, registration)?;
            if new_definitions.contains(&registration.activity.work_key) {
                self.store_dependencies(owner, registration)?;
            }
        }
        Ok(inserted)
    }

    /// Make the dispatch decision once under the writer lock. Recovery may
    /// resume at an intermediate state, so append only the remaining events.
    pub fn start_activity(
        &self,
        owner: &RunOwner,
        work_key: &str,
        mut expected: ActivityState,
    ) -> RunRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        use ActivityState::{Admitted, Pending, Ready, Running};
        let steps = match expected {
            Pending => &[Ready, Admitted, Running][..],
            Ready => &[Admitted, Running],
            Admitted => &[Running],
            _ => return Err(RunRepoError::Invalid("activity is not awaiting dispatch")),
        };
        storage::label(work_key)?;
        let transaction = self.write()?;
        self.require_owner(owner, RunState::Running)?;
        self.require_activity_link(owner, work_key)?;
        self.require_dependencies_succeeded(owner, work_key)?;
        for &next in steps {
            self.apply_transition(
                owner,
                RunActivityUpdate {
                    work_key,
                    expected,
                    next,
                    receipt: None,
                    failure: None,
                },
            )?;
            expected = next;
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn transition_activity(
        &self,
        owner: &RunOwner,
        update: RunActivityUpdate<'_>,
    ) -> RunRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        let transaction = self.write()?;
        self.transition_activity_in_transaction(owner, update)?;
        transaction.commit()?;
        Ok(())
    }

    /// The caller holds BEGIN IMMEDIATE and commits the proof, state and event together.
    /// Any error must abort the caller's transaction.
    pub fn transition_activity_in_transaction(
        &self,
        owner: &RunOwner,
        update: RunActivityUpdate<'_>,
    ) -> RunRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.require_transaction()?;
        owner.validate()?;
        storage::label(update.work_key)?;
        if let Some(receipt) = update.receipt {
            storage::label(receipt)?;
        }
        self.require_owner(owner, RunState::Running)?;
        self.require_activity_link(owner, update.work_key)?;
        if matches!(
            update.next,
            ActivityState::Ready | ActivityState::Admitted | ActivityState::Running
        ) {
            self.require_dependencies_succeeded(owner, update.work_key)?;
        }
        self.apply_transition(owner, update)
    }

    fn apply_transition(&self, owner: &RunOwner, update: RunActivityUpdate<'_>) -> RunRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        let changed = StructureActivityRepo::<M>::from_conn(self.conn).transition(
            &owner.key.case_id,
            &owner.activity_run_id()?,
            update.work_key,
            &owner.attempt_id,
            &owner.owner_id,
            update.expected,
            update.next,
            update.receipt,
            update.failure,
        )?;
        if !changed {
            return Err(RunRepoError::LostOwner);
        }
        self.append_event(
            owner,
            &RunEvent::ActivityStateChanged {
                work_key: update.work_key.into(),
                state: update.next,
                receipt: update.receipt.map(str::to_owned),
                failure: update.failure.cloned(),
            },
        )?;
        Ok(())
    }

    pub(super) fn require_activity_link(
        &self,
        owner: &RunOwner,
        work_key: &str,
    ) -> RunRepoResult<()> {
        let exists: bool = self
            .conn
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM structure_run_activity_links
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND work_key=?4)",
            )?
            .query_row(
                params![
                    owner.key.case_id,
                    owner.key.run_id,
                    owner.attempt_id,
                    work_key
                ],
                |row| row.get(0),
            )?;
        if !exists {
            return Err(RunRepoError::NotFound);
        }
        Ok(())
    }

    fn link_activity(
        &self,
        owner: &RunOwner,
        registration: &RunActivityRegistration,
    ) -> RunRepoResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        let activity_repo = StructureActivityRepo::<M>::from_conn(self.conn);
        let record = &registration.activity;
        activity_repo.insert_pending(record)?;
        let prior = activity_repo
            .get(&record.case_id, &record.run_id, &record.work_key)?
            .ok_or(RunRepoError::NotFound)?;
        if prior.attempt_id != owner.attempt_id || prior.owner_id != owner.owner_id {
            return Err(RunRepoError::LostOwner);
        }
        let exists: bool = self
            .conn
            .query_row(
                "SELECT 1 FROM structure_run_activity_links
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND work_key=?4",
                params![
                    owner.key.case_id,
                    owner.key.run_id,
                    owner.attempt_id,
                    record.work_key
                ],
                |_| Ok(true),
            )
            .optional()?
            .unwrap_or(false);
        if exists {
            return Ok(false);
        }
        let sequence = self.append_event(
            owner,
            &RunEvent::ActivityRegistered {
                work_key: record.work_key.clone(),
            },
        )?;
        self.conn.execute(
            "INSERT INTO structure_run_activity_links(
                case_id,run_id,attempt_id,work_key,activity_run_id,event_sequence
             ) VALUES (?1,?2,?3,?4,?5,?6)",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                record.work_key,
                record.run_id,
                sequence,
            ],
        )?;
        Ok(true)
    }
}

fn validate_batch(registrations: &[RunActivityRegistration]) -> RunRepoResult<()> {
    if registrations.is_empty()
        || registrations.len() > storage::MAX_REGISTRATION_BATCH
        || registrations
            .iter()
            .map(|entry| entry.dependencies.len())
            .sum::<usize>()
            > storage::MAX_REGISTRATION_DEPENDENCIES
    {
        return Err(RunRepoError::Limit("activity registration batch"));
    }
    let unique = registrations
        .iter()
        .map(|entry| &entry.activity.work_key)
        .collect::<BTreeSet<_>>();
    if unique.len() != registrations.len() {
        return Err(RunRepoError::Conflict(
            "duplicate work key in registration batch",
        ));
    }
    Ok(())
}
