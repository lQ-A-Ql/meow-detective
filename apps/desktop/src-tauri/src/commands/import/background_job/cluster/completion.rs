use std::sync::{atomic::AtomicBool, Arc};

use super::super::types::{
    BackgroundLinuxEvidenceSetImportJob, BrowseableEvidenceSetImport, EvidenceSetImportSummary,
};
use tauri::AppHandle;
use transport::CommandError;

use super::{
    completion_finish::{finish_ready_import, ReadyImportState},
    failures::complete_evidence_set_import_with_failures,
    materialization::{materialize_layers, registered_layers, MaterializationContext},
    topology::project_topology_or_fail,
};

pub(super) fn complete_evidence_set_import(
    connection: &rusqlite::Connection,
    job_repo: &super::JobRepo<'_>,
    job: &BackgroundLinuxEvidenceSetImportJob,
    app: Option<&AppHandle>,
    summary: EvidenceSetImportSummary,
    cancel_token: Arc<AtomicBool>,
) -> Result<Option<BrowseableEvidenceSetImport>, CommandError> {
    let total_members = job.plan.members.len() as u32;
    if summary.failed_count > 0 {
        return complete_evidence_set_import_with_failures(
            connection,
            job_repo,
            job,
            app,
            summary,
            total_members,
            &cancel_token,
        )
        .map(|()| None);
    }
    let topology = project_topology_or_fail(connection, job_repo, job, app, &summary)?;
    let context = MaterializationContext {
        connection,
        job_repo,
        job,
        app,
        summary: &summary,
        cancel: &cancel_token,
    };
    let Some(materialized) = materialize_layers(registered_layers(), &context)? else {
        return Ok(None);
    };
    finish_ready_import(
        connection,
        job_repo,
        job,
        app,
        &summary,
        ReadyImportState {
            materialized_sources: materialized,
            ceph_scope_id: topology.ceph_scope_id,
        },
        cancel_token,
    )
}
