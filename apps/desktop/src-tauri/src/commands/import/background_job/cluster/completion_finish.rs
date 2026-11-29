use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

use super::super::{
    cluster_output::build_derived_processing_job,
    cluster_presence::assess_cephfs_presence,
    cluster_status::materialize_ceph_scope_rbd_sources,
    status::{cancel_job, fail_linux_evidence_set_job},
    types::{
        BackgroundLinuxEvidenceSetImportJob, BrowseableEvidenceSetImport, EvidenceSetImportSummary,
    },
};
use app_services::cluster_service;
use tauri::AppHandle;
use transport::CommandError;

pub(super) struct ReadyImportState {
    pub(super) materialized_sources: BTreeMap<&'static str, Vec<domain::DataSource>>,
    pub(super) ceph_scope_id: Option<String>,
}

pub(super) fn finish_ready_import(
    connection: &rusqlite::Connection,
    job_repo: &super::JobRepo<'_>,
    job: &BackgroundLinuxEvidenceSetImportJob,
    app: Option<&AppHandle>,
    summary: &EvidenceSetImportSummary,
    state: ReadyImportState,
    cancel_token: Arc<AtomicBool>,
) -> Result<Option<BrowseableEvidenceSetImport>, CommandError> {
    let total_members = job.plan.members.len() as u32;
    if let Err(error) = cluster_service::update_linux_evidence_set_import_state(
        connection,
        &job.plan.import_set_id,
        "ready",
        summary.ready_count,
        summary.failed_count,
        None,
    ) {
        return fail_linux_evidence_set_job(
            job_repo,
            &job.job_id,
            app,
            Some((
                connection,
                &job.plan.import_set_id,
                summary.ready_count,
                summary.failed_count,
            )),
            CommandError::from_typed_service_error(error),
        )
        .map(|_| None);
    }
    let derived_note = materialization_note(&state);
    let mut processing_sources = state
        .materialized_sources
        .values()
        .flatten()
        .map(|source| source.id.clone())
        .collect::<Vec<_>>();
    let Some(ceph_scope_id) = state.ceph_scope_id else {
        return Ok(Some(BrowseableEvidenceSetImport {
            processing: build_derived_processing_job(job, processing_sources),
            parent_job_id: job.job_id.clone(),
            completion_detail: format!(
                "Imported Linux evidence set {}: {}/{} source(s) ready; no Ceph scope proven{}",
                job.plan.import_set_name, summary.ready_count, total_members, derived_note
            ),
        }));
    };
    let ceph_scope_id = domain::CephScopeId(ceph_scope_id);
    assess_cephfs_presence(connection, job, &ceph_scope_id);
    let Some(derived_sources) = materialize_ceph_scope_rbd_sources(
        connection,
        job_repo,
        job,
        app,
        summary,
        &ceph_scope_id,
        Arc::clone(&cancel_token),
    )?
    else {
        return Ok(None);
    };
    if cancel_token.load(Ordering::Relaxed) {
        cancel_job(
            job_repo,
            &job.job_id,
            app,
            "Linux evidence-set import cancelled after RBD materialization",
        );
        return Ok(None);
    }
    let completion_detail = format!(
        "Imported Linux evidence set {}: {}/{} image(s) ready{}",
        job.plan.import_set_name, summary.ready_count, total_members, derived_note
    );
    tracing::info!(
        import_set_id = %job.plan.import_set_id,
        members = total_members,
        imported = summary.ready_count,
        materialized = ?state
            .materialized_sources
            .iter()
            .map(|(layer, sources)| (*layer, sources.len()))
            .collect::<BTreeMap<_, _>>(),
        derived_sources = derived_sources.len(),
        summaries = ?summary.member_messages,
        "Linux evidence-set import is browseable and awaiting derived-task admission"
    );
    processing_sources.extend(
        derived_sources
            .into_iter()
            .map(|source| source.data_source.id),
    );
    Ok(Some(BrowseableEvidenceSetImport {
        processing: build_derived_processing_job(job, processing_sources),
        parent_job_id: job.job_id.clone(),
        completion_detail,
    }))
}

fn materialization_note(state: &ReadyImportState) -> String {
    let notes = state
        .materialized_sources
        .iter()
        .filter(|(_, sources)| !sources.is_empty())
        .map(|(layer, sources)| format!("{} {} source(s)", sources.len(), layer))
        .collect::<Vec<_>>();
    if notes.is_empty() {
        String::new()
    } else {
        format!("; {} materialized", notes.join(" and "))
    }
}
