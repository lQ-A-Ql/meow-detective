use domain::structure::{RunKey, StructureInputRef, StructureSubmission};
use persistence_sqlite::repositories::{
    structure_lifecycle_repo::StructureLifecycleRepo,
    structure_run_repo::{RunCreation, StructureRunRepo},
};
use rusqlite::{Connection, Transaction, TransactionBehavior};
use sha2::{Digest, Sha256};

use crate::structure_intake_service::{prepare_structure_intake, PrepareStructureIntake};

use super::{preparation, StructureImportError, StructureImportRequest, StructureImportResult};

pub fn submit_structure_import(request: StructureImportRequest<'_>) -> StructureImportResult {
    submit_with_evidence_task(request, None)
}

pub fn submit_structure_import_for_task(
    request: StructureImportRequest<'_>,
    task_id: &str,
) -> StructureImportResult {
    submit_with_evidence_task(request, Some(task_id))
}

fn submit_with_evidence_task(
    request: StructureImportRequest<'_>,
    evidence_task_id: Option<&str>,
) -> StructureImportResult {
    let client_key = format!("source-import:{}", request.client_request_key);
    let submission = preparation::prepare(&request)?;
    if let Some(existing) = resume_existing(&request, &client_key, &submission)? {
        if let Some(task_id) = evidence_task_id {
            StructureLifecycleRepo::new(request.connection)
                .bind_evidence_task(&existing.run.registration.owner, task_id)?;
        }
        return Ok(existing);
    }

    let manifest = request
        .evidence_set
        .map(|plan| {
            let payload =
                source_reconstruction::cluster_service::render_linux_evidence_set_manifest(
                    request.case_root,
                    plan,
                )?;
            Ok::<_, StructureImportError>((plan.import_set_id.clone(), payload))
        })
        .transpose()?;

    let transaction =
        Transaction::new_unchecked(request.connection, TransactionBehavior::Immediate)
            .map_err(persistence_sqlite::DbError::from)?;
    authorize_inputs(&request, &submission, &transaction)?;
    if let Some(plan) = request.evidence_set {
        source_reconstruction::cluster_service::register_linux_evidence_set_import(
            &transaction,
            request.case_id,
            plan,
        )?;
    }
    let creation = crate::structure_run_service::submit_structure_run(
        &transaction,
        request.case_id,
        &submission,
        &client_key,
        Some(request.job_id.0.clone()),
    )?;
    let run_id = &creation.run.registration.owner.key.run_id;
    StructureLifecycleRepo::new(&transaction).insert_request(
        &request.case_id.0,
        request.client_request_key,
        run_id,
        &request.job_id.0,
        &creation.run.registration.request.request_sha256,
    )?;
    if let Some(task_id) = evidence_task_id {
        StructureLifecycleRepo::new(&transaction)
            .bind_evidence_task(&creation.run.registration.owner, task_id)?;
    }
    if let (Some(plan), Some((_, payload))) = (request.evidence_set, &manifest) {
        StructureLifecycleRepo::new(&transaction).insert_manifest(
            &request.case_id.0,
            run_id,
            &plan.import_set_id,
            "linux-evidence-set-manifest-v2",
            std::str::from_utf8(payload).map_err(|_| StructureImportError::InputSettings)?,
            &digest(payload),
        )?;
    }
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;

    if let Some((import_set_id, payload)) = manifest {
        match source_reconstruction::cluster_service::write_linux_evidence_set_manifest_payload(
            request.case_root,
            &import_set_id,
            &payload,
        ) {
            Ok(_) => StructureLifecycleRepo::new(request.connection)
                .mark_manifest_written(&request.case_id.0, run_id)?,
            Err(error) => {
                StructureLifecycleRepo::new(request.connection).mark_manifest_failed(
                    &request.case_id.0,
                    run_id,
                    &error.to_string(),
                )?;
                return Err(error.into());
            }
        }
    }
    Ok(creation)
}

fn resume_existing(
    request: &StructureImportRequest<'_>,
    client_key: &str,
    submission: &StructureSubmission,
) -> Result<Option<RunCreation>, StructureImportError> {
    let Some(binding) = StructureLifecycleRepo::new(request.connection)
        .find_request(&request.case_id.0, request.client_request_key)?
    else {
        return Ok(None);
    };
    if binding.request_sha256 != submission.fingerprint()? {
        return Err(StructureImportError::InputSettings);
    }
    let run = StructureRunRepo::new(request.connection)
        .get(&RunKey {
            case_id: request.case_id.0.clone(),
            run_id: binding.run_id.clone(),
        })?
        .ok_or(StructureImportError::InputSettings)?;
    if run.registration.client_request_key != client_key
        || run.registration.job_id.as_deref() != Some(binding.job_id.as_str())
    {
        return Err(StructureImportError::InputSettings);
    }
    if let Some(handoff) = StructureLifecycleRepo::new(request.connection)
        .find_manifest(&request.case_id.0, &binding.run_id)?
    {
        if handoff.status != "written" {
            let import_set_id = manifest_import_set_id(&run)?;
            source_reconstruction::cluster_service::write_linux_evidence_set_manifest_payload(
                request.case_root,
                import_set_id,
                handoff.manifest_payload.as_bytes(),
            )?;
            StructureLifecycleRepo::new(request.connection)
                .mark_manifest_written(&request.case_id.0, &binding.run_id)?;
        }
    }
    Ok(Some(RunCreation {
        created: false,
        run,
    }))
}

fn manifest_import_set_id(
    run: &persistence_sqlite::repositories::structure_run_repo::RunRecord,
) -> Result<&str, StructureImportError> {
    run.registration
        .request
        .payload
        .get("importOptions")
        .and_then(|value| value.get("sources"))
        .and_then(|value| value.as_array())
        .and_then(|value| value.first())
        .and_then(|value| value.get("importSet"))
        .and_then(|value| value.get("id"))
        .and_then(|value| value.as_str())
        .ok_or(StructureImportError::InputSettings)
}

fn authorize_inputs(
    request: &StructureImportRequest<'_>,
    submission: &StructureSubmission,
    connection: &Connection,
) -> Result<(), StructureImportError> {
    for (input, config) in submission.inputs.iter().zip(&request.sources) {
        if let StructureInputRef::Intake { intake } = input {
            prepare_structure_intake(PrepareStructureIntake {
                connection,
                active_case_id: request.case_id,
                submission,
                input: intake,
                source_kind: preparation::bootstrap_kind(&config.kind)?,
                source_path: &config.source_path,
            })?;
        }
    }
    Ok(())
}

fn digest(payload: &[u8]) -> String {
    hex::encode(Sha256::digest(payload))
}
