use domain::structure::RunKey;
use import_core::pipeline::ImportSourceConfig;
use persistence_sqlite::repositories::RunCreation;
use persistence_sqlite::repositories::StructureLifecycleRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use persistence_sqlite::{CaseReadAccess, CaseWriteTx};
use sha2::{Digest, Sha256};

use crate::structure_intake_service::{
    authorize_import, InspectedInput, StructureIntakeServiceError,
};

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
    if request.connection.in_transaction() {
        return Err(StructureIntakeServiceError::ActiveTransaction.into());
    }
    let StructureImportRequest {
        connection,
        case_root,
        case_id,
        job_id,
        client_request_key,
        sources,
        evidence_set,
        max_import_workers,
        max_analysis_workers,
        analysis_mode,
    } = request;
    let inspections = inspect_inputs(connection, case_id, client_request_key, &sources)?;
    let creation = connection.with_immediate_tx(|transaction| {
        submit_in_transaction(
            StructureImportRequest {
                connection: transaction,
                case_root,
                case_id,
                job_id,
                client_request_key,
                sources,
                evidence_set,
                max_import_workers,
                max_analysis_workers,
                analysis_mode,
            },
            inspections,
            evidence_task_id,
        )
    })?;
    super::recovery::recover_run_manifest(
        connection,
        case_root,
        &creation.run.registration.owner.key,
    )?;
    Ok(creation)
}

pub(super) fn submit_in_transaction(
    request: StructureImportRequest<'_, CaseWriteTx<'_>>,
    inspections: Vec<Option<InspectedInput>>,
    evidence_task_id: Option<&str>,
) -> StructureImportResult {
    let client_key = format!("source-import:{}", request.client_request_key);
    if let Some(existing) = resume_existing(&request, &client_key)? {
        if let Some(task_id) = evidence_task_id {
            StructureLifecycleRepo::new(request.connection)
                .bind_evidence_task(&existing.run.registration.owner, task_id)?;
        }
        return Ok(existing);
    }
    let submission = preparation::prepare(&request)?;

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

    authorize_import(
        request.connection,
        request.case_id,
        &submission,
        inspections,
    )?;
    let connection = &*request.connection;
    if let Some(plan) = request.evidence_set {
        source_reconstruction::cluster_service::register_linux_evidence_set_import(
            connection,
            request.case_id,
            plan,
        )?;
    }
    let creation = crate::structure_run_service::submit_structure_run(
        connection,
        request.case_id,
        &submission,
        &client_key,
        Some(request.job_id.0.clone()),
    )?;
    let run_id = &creation.run.registration.owner.key.run_id;
    StructureLifecycleRepo::new(connection).insert_request(
        &request.case_id.0,
        request.client_request_key,
        run_id,
        &request.job_id.0,
        &creation.run.registration.request.request_sha256,
        &super::recovery::request_identity(&request)?,
    )?;
    if let Some(task_id) = evidence_task_id {
        StructureLifecycleRepo::new(connection)
            .bind_evidence_task(&creation.run.registration.owner, task_id)?;
    }
    if let (Some(plan), Some((_, payload))) = (request.evidence_set, &manifest) {
        StructureLifecycleRepo::new(connection).insert_manifest(
            &request.case_id.0,
            run_id,
            &plan.import_set_id,
            "linux-evidence-set-manifest-v2",
            std::str::from_utf8(payload).map_err(|_| StructureImportError::InputSettings)?,
            &digest(payload),
        )?;
    }
    Ok(creation)
}

fn resume_existing(
    request: &StructureImportRequest<'_, impl CaseReadAccess + ?Sized>,
    client_key: &str,
) -> Result<Option<RunCreation>, StructureImportError> {
    let Some(binding) = StructureLifecycleRepo::new(request.connection)
        .find_request(&request.case_id.0, request.client_request_key)?
    else {
        return Ok(None);
    };
    if binding.input_sha256.as_deref() != Some(super::recovery::request_identity(request)?.as_str())
    {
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
    Ok(Some(RunCreation {
        created: false,
        run,
    }))
}

pub(super) fn inspect_inputs(
    connection: &impl CaseReadAccess,
    case: &domain::CaseId,
    key: &str,
    sources: &[ImportSourceConfig],
) -> Result<Vec<Option<InspectedInput>>, StructureImportError> {
    // Replaying an accepted request must not reopen a moved or retired image.
    // The transaction still decides ownership and checks the request identity.
    if StructureLifecycleRepo::new(connection)
        .find_request(&case.0, key)?
        .is_some()
    {
        return Ok(Vec::new());
    }
    sources
        .iter()
        .map(|config| {
            if config.existing_data_source_id.is_some()
                && config.kind != domain::DataSourceKind::NestedRange
            {
                return Ok(None);
            }
            Ok(Some(InspectedInput::inspect(
                preparation::bootstrap_kind(&config.kind)?,
                &config.source_path,
            )?))
        })
        .collect()
}

fn digest(payload: &[u8]) -> String {
    hex::encode(Sha256::digest(payload))
}
