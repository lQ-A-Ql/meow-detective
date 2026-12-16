use domain::structure::{
    ActivityState, BootstrapActivityDefinition, RunOwner, StructureInputRef, StructureSubmission,
};
use rusqlite::params;

use crate::repositories::{
    structure_activity_repo::ActivityRecord,
    structure_intake_repo::{StructureIntakeError, StructureIntakeRepo},
};

use super::{storage, RunActivityRegistration, RunRepoError, RunRepoResult, StructureRunRepo};

impl<M: crate::CaseAccessMode> StructureRunRepo<'_, M> {
    pub fn register_bootstrap_activities(
        &self,
        owner: &RunOwner,
        definitions: &[BootstrapActivityDefinition],
    ) -> RunRepoResult<usize>
    where
        M: crate::CaseWriteMode,
    {
        owner.validate()?;
        if definitions.is_empty() || definitions.len() > storage::MAX_REGISTRATION_BATCH {
            return Err(RunRepoError::Limit("bootstrap activity registration batch"));
        }
        let run = self.get(&owner.key)?.ok_or(RunRepoError::NotFound)?;
        let request = &run.registration.request;
        if request.schema != "structure-submission-v1" {
            return Err(RunRepoError::Invalid("bootstrap request schema"));
        }
        let submission: StructureSubmission = serde_json::from_value(request.payload.clone())?;
        if submission.case_id != owner.key.case_id
            || submission
                .fingerprint()
                .map_err(|_| RunRepoError::Invalid("bootstrap request digest"))?
                != request.request_sha256
        {
            return Err(RunRepoError::Invalid("bootstrap request binding"));
        }
        let mut registrations = Vec::with_capacity(definitions.len());
        for definition in definitions {
            definition
                .validate()
                .map_err(|_| RunRepoError::Invalid("bootstrap activity definition"))?;
            require_authorized_input(self, definition, &submission, &request.request_sha256)?;
            registrations.push(registration(owner, definition)?);
        }
        self.register_activities(owner, &registrations)
    }

    pub(super) fn require_submitted_input_results(&self, owner: &RunOwner) -> RunRepoResult<()> {
        let run = self.get(&owner.key)?.ok_or(RunRepoError::NotFound)?;
        let required =
            crate::repositories::structure_run_control_repo::StructureRunControlRepo::<M>::from_conn(
                self.conn,
            )
            .required_input_source_ids(owner)
            .map_err(|error| error.into_run_error())?;
        let inputs: Vec<StructureInputRef> = match run.registration.request.payload.get("inputs") {
            Some(value) => serde_json::from_value(value.clone())?,
            None => Vec::new(),
        };
        let tickets = inputs
            .into_iter()
            .filter_map(|input| match input {
                StructureInputRef::Intake { intake } if required.contains(&intake.source_id) => {
                    Some(intake.ticket_id)
                }
                StructureInputRef::Intake { .. } => None,
                StructureInputRef::Registered { .. } => None,
            })
            .collect::<std::collections::BTreeSet<_>>();
        let missing: bool = self.conn.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM json_each(?5) AS selected
                WHERE NOT EXISTS(
                    SELECT 1 FROM structure_run_inputs AS input
                    WHERE input.case_id=?1 AND input.run_id=?2 AND input.attempt_id=?3
                        AND input.owner_id=?4 AND input.ticket_id=selected.value
                )
             )",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                owner.owner_id,
                serde_json::to_string(&tickets)?,
            ],
            |row| row.get(0),
        )?;
        if missing {
            return Err(RunRepoError::Invalid(
                "submitted input has no persisted result",
            ));
        }
        Ok(())
    }
}

fn registration(
    owner: &RunOwner,
    definition: &BootstrapActivityDefinition,
) -> RunRepoResult<RunActivityRegistration> {
    Ok(RunActivityRegistration {
        activity: ActivityRecord {
            case_id: owner.key.case_id.clone(),
            run_id: owner.activity_run_id()?,
            work_key: definition
                .key()
                .map_err(|_| RunRepoError::Invalid("bootstrap work identity"))?,
            attempt_id: owner.attempt_id.clone(),
            owner_id: owner.owner_id.clone(),
            definition_sha256: definition
                .definition_digest()
                .map_err(|_| RunRepoError::Invalid("bootstrap definition digest"))?,
            input_capability_ids: definition.work.input_capability_versions.clone(),
            target_id: definition.input_subject_id.clone(),
            state: ActivityState::Pending,
            output_receipt: None,
            failure: None,
        },
        definition: serde_json::to_value(definition)?,
        dependencies: definition.dependencies.clone(),
    })
}

fn require_authorized_input<M: crate::CaseAccessMode>(
    repository: &StructureRunRepo<'_, M>,
    definition: &BootstrapActivityDefinition,
    submission: &StructureSubmission,
    request_sha256: &str,
) -> RunRepoResult<()> {
    let input = &definition.bootstrap.input;
    if definition.bootstrap.request_sha256 != request_sha256
        || !submission.inputs.contains(&StructureInputRef::Intake {
            intake: input.clone(),
        })
    {
        return Err(RunRepoError::Invalid(
            "bootstrap input request authorization",
        ));
    }
    let ticket = StructureIntakeRepo::<M>::from_conn(repository.conn)
        .find(&input.case_id, &input.ticket_id)
        .map_err(intake_error)?
        .ok_or(RunRepoError::NotFound)?;
    let locator: serde_json::Value = serde_json::from_str(&ticket.locator_json)?;
    let authorized: domain::structure::StructureBootstrapDefinition = serde_json::from_value(
        locator
            .get("definition")
            .cloned()
            .ok_or(RunRepoError::Invalid("bootstrap intake definition"))?,
    )?;
    if ticket.input != *input
        || ticket.request_sha256 != request_sha256
        || authorized != definition.bootstrap
    {
        return Err(RunRepoError::Invalid("bootstrap intake authorization"));
    }
    Ok(())
}

fn intake_error(error: StructureIntakeError) -> RunRepoError {
    match error {
        StructureIntakeError::Database(error) => RunRepoError::Database(error),
        StructureIntakeError::Json(error) => error.into(),
        StructureIntakeError::InvalidAuthorization
        | StructureIntakeError::InvalidLocator
        | StructureIntakeError::ConflictingAuthorization
        | StructureIntakeError::NotFound
        | StructureIntakeError::LostOwner
        | StructureIntakeError::SourceMismatch => RunRepoError::Invalid("bootstrap intake record"),
    }
}
