use persistence_sqlite::repositories::RunCreation;
use source_kernel::source_db::ActiveCase;
use structure_runtime::intake::recover_run_manifest;
use structure_runtime::intake::replay_import_job;
use structure_runtime::intake::submit_import_job;
use structure_runtime::intake::ImportJobRequest;

use super::{planner, ImportError, ImportRequest};

pub(super) fn submit(
    active: &ActiveCase,
    request: &ImportRequest,
) -> Result<RunCreation, ImportError> {
    request.validate()?;
    let input_sha256 = input_digest(&active.meta.id.0, request)?;
    let mut connection = source_kernel::source_db::open_existing_case_db(&active.db_path())?;
    if let Some(existing) = replay_import_job(
        &connection,
        &active.meta.id,
        &request.client_request_key,
        &input_sha256,
    )? {
        recover_run_manifest(
            &connection,
            &active.case_root,
            &existing.run.registration.owner.key,
        )?;
        return Ok(existing);
    }
    let plan = planner::plan(request)?;
    Ok(submit_import_job(ImportJobRequest {
        connection: &mut connection,
        root: &active.case_root,
        case_id: &active.meta.id,
        request_key: &request.client_request_key,
        input_sha256: &input_sha256,
        sources: plan.sources,
        evidence_set: plan.evidence_set.as_ref(),
        analysis_mode: request.settings.analysis_mode,
        max_import_workers: request.settings.max_import_workers,
        max_analysis_workers: request.settings.max_analysis_workers,
    })?)
}

fn input_digest(case_id: &str, request: &ImportRequest) -> Result<String, ImportError> {
    Ok(domain::structure::canonical_identity_digest(
        "desktop-import-request-v1",
        &(
            case_id,
            &request.source_path,
            request.source_kind.as_str(),
            request.platform.as_storage_str(),
            &request.profile,
            request.settings.analysis_mode,
            request.settings.max_import_workers,
            request.settings.max_analysis_workers,
        ),
    )?)
}
