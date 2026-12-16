use domain::structure::{
    canonical_identity_digest, ActivityState, ActivitySubject, BootstrapActivityDefinition,
    RunOwner, TargetCoverage, WorkIdentity,
};
use rusqlite::{params, OptionalExtension};
use serde::Deserialize;
use serde_json::Value;

use super::{storage, RunActivityRegistration, RunRepoError, RunRepoResult, StructureRunRepo};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DefinitionBinding {
    work: WorkIdentity,
    subject: ActivitySubject,
    requested_coverage: Option<TargetCoverage>,
    dependencies: std::collections::BTreeSet<String>,
}

pub(super) fn validate(
    owner: &RunOwner,
    registration: &RunActivityRegistration,
) -> RunRepoResult<String> {
    let activity = &registration.activity;
    activity.validate()?;
    storage::label(&activity.work_key)?;
    storage::label(&activity.target_id)?;
    if activity.state != ActivityState::Pending
        || activity.case_id != owner.key.case_id
        || activity.run_id != owner.activity_run_id()?
        || activity.attempt_id != owner.attempt_id
        || activity.owner_id != owner.owner_id
    {
        return Err(RunRepoError::Invalid(
            "activity registration owner or initial state",
        ));
    }
    if registration.dependencies.len() > storage::MAX_DEPENDENCIES {
        return Err(RunRepoError::Limit("activity dependencies"));
    }
    for dependency in &registration.dependencies {
        storage::label(dependency)?;
        if dependency == &activity.work_key {
            return Err(RunRepoError::DependencyCycle);
        }
    }
    let json = storage::object(&registration.definition)?;
    let digest =
        canonical_identity_digest("structure-activity-definition-v1", &registration.definition)
            .map_err(|_| RunRepoError::Invalid("activity definition digest"))?;
    match registration.definition.get("kind") {
        None => validate_standard_binding(owner, registration)?,
        Some(Value::String(kind)) if kind == "source_bootstrap" => {
            validate_bootstrap_binding(owner, registration)?
        }
        Some(_) => return Err(RunRepoError::Invalid("unknown activity definition kind")),
    }
    if digest != activity.definition_sha256 {
        return Err(RunRepoError::Invalid("activity definition digest binding"));
    }
    Ok(json)
}

fn validate_standard_binding(
    owner: &RunOwner,
    registration: &RunActivityRegistration,
) -> RunRepoResult<()> {
    let activity = &registration.activity;
    let binding: DefinitionBinding = serde_json::from_value(registration.definition.clone())?;
    binding
        .subject
        .validate_coverage(binding.requested_coverage.as_ref())
        .map_err(|_| RunRepoError::Invalid("activity subject coverage"))?;
    let selector_digest = binding
        .subject
        .selector_digest()
        .map_err(|_| RunRepoError::Invalid("activity subject digest"))?;
    if binding
        .subject
        .source()
        .is_some_and(|capture| capture.source.case_id != owner.key.case_id)
    {
        return Err(RunRepoError::Invalid("activity subject case"));
    }
    if binding
        .work
        .key()
        .map_err(|_| RunRepoError::Invalid("work identity"))?
        != activity.work_key
        || binding.work.input_capability_versions != activity.input_capability_ids
        || binding.work.selector_sha256 != selector_digest
        || binding
            .subject
            .identity()
            .map_err(|_| RunRepoError::Invalid("activity subject identity"))?
            != activity.target_id
        || binding.dependencies != registration.dependencies
    {
        return Err(RunRepoError::Invalid("activity definition binding"));
    }
    Ok(())
}

fn validate_bootstrap_binding(
    owner: &RunOwner,
    registration: &RunActivityRegistration,
) -> RunRepoResult<()> {
    let definition: BootstrapActivityDefinition =
        serde_json::from_value(registration.definition.clone())?;
    let activity = &registration.activity;
    if definition.bootstrap.input.case_id != owner.key.case_id
        || definition
            .key()
            .map_err(|_| RunRepoError::Invalid("bootstrap work identity"))?
            != activity.work_key
        || definition.work.input_capability_versions != activity.input_capability_ids
        || definition.input_subject_id != activity.target_id
        || definition.dependencies != registration.dependencies
    {
        return Err(RunRepoError::Invalid(
            "bootstrap activity definition binding",
        ));
    }
    Ok(())
}

impl<M: crate::CaseAccessMode> StructureRunRepo<'_, M> {
    pub(super) fn store_definition(
        &self,
        owner: &RunOwner,
        registration: &RunActivityRegistration,
        json: &str,
    ) -> RunRepoResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        let activity = &registration.activity;
        let prior: Option<(String, String)> = self
            .conn
            .query_row(
                "SELECT definition_sha256,definition_json FROM structure_run_activity_definitions
             WHERE case_id=?1 AND run_id=?2 AND work_key=?3",
                params![owner.key.case_id, owner.key.run_id, activity.work_key],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if let Some((digest, stored)) = prior {
            let payload: Value = serde_json::from_str(&stored)?;
            if digest != activity.definition_sha256
                || payload != registration.definition
                || self.dependencies(&owner.key, &activity.work_key)? != registration.dependencies
            {
                return Err(RunRepoError::Conflict("activity definition"));
            }
            return Ok(false);
        }
        self.conn.execute(
            "INSERT INTO structure_run_activity_definitions(
                case_id,run_id,work_key,definition_sha256,definition_json
             ) VALUES (?1,?2,?3,?4,?5)",
            params![
                owner.key.case_id,
                owner.key.run_id,
                activity.work_key,
                activity.definition_sha256,
                json,
            ],
        )?;
        Ok(true)
    }
}
