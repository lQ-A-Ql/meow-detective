use domain::structure::{StructureInputRef, StructureSubmission};
use persistence_sqlite::repositories::structure_run_repo::StructureRunRepo;

use crate::structure_intake_service::{prepare_structure_intake, PrepareStructureIntake};

use super::{preparation, StructureImportRequest, StructureImportResult};

pub fn submit_structure_import(request: StructureImportRequest<'_>) -> StructureImportResult {
    let key = format!("source-import:{}", request.job_id.0);
    let submission = preparation::prepare(&request)?;
    if StructureRunRepo::new(request.connection)
        .find_by_client_key(&request.case_id.0, &key)?
        .is_none()
    {
        authorize_inputs(&request, &submission)?;
        if let Some(plan) = request.evidence_set {
            source_reconstruction::cluster_service::register_linux_evidence_set_import(
                request.connection,
                request.case_id,
                plan,
            )?;
            source_reconstruction::cluster_service::write_linux_evidence_set_manifest(
                request.case_root,
                plan,
            )?;
        }
    }
    Ok(crate::structure_run_service::submit_structure_run(
        request.connection,
        request.case_id,
        &submission,
        &key,
        Some(request.job_id.0.clone()),
    )?)
}

fn authorize_inputs(
    request: &StructureImportRequest<'_>,
    submission: &StructureSubmission,
) -> Result<(), super::StructureImportError> {
    for (input, config) in submission.inputs.iter().zip(&request.sources) {
        if let StructureInputRef::Intake { intake } = input {
            prepare_structure_intake(PrepareStructureIntake {
                connection: request.connection,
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
