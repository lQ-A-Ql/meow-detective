use domain::{structure::StructureNodeKind, CaseId, DataSource, EntryType, FileEntry};
use evidence_access::file_service::{read_file_bytes_for_case, SourceReadContext};
use persistence_source::repositories::ArtifactRepo;
use persistence_source::repositories::CephOsdRepo;
use persistence_source::repositories::FileRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::DbError;
use serde_json::json;
use sha2::{Digest, Sha256};

use super::model::{Evidence, FactProjection};
use super::StructureFactError;

const MAX_FILES: usize = 256;
const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_SOURCE_BYTES: u64 = 64 * 1024 * 1024;

pub(super) fn collect_source(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &std::path::Path,
    case_id: &CaseId,
    source: &DataSource,
    state: &str,
    graph: &mut FactProjection,
) -> Result<(), StructureFactError> {
    let revisions = SourceRevisionRepo::new(conn);
    let (reference, revision) = match revisions.find_current(&case_id.0, &source.id.0) {
        Ok(Some(revision)) => revision,
        Ok(None) => {
            graph.node(
                format!("source:{}@unknown", source.id.0),
                StructureNodeKind::SourceRevision,
                &source.name,
                json!({"sourceId": source.id.0, "status": "needs_evidence", "reason": "missing_revision"}),
            );
            return Ok(());
        }
        Err(error) => return Err(error.into()),
    };
    revisions.require_current(&reference)?;
    let ready =
        source_kernel::source_db::open_reconstruction_source_by_id(conn, root, case_id, &source.id)
            .map_err(|error| error.into_db_error())?;
    let scope = if state == "ready" {
        Some(evidence_access::source_runtime::acquire_catalog_scope(
            conn, root, &reference,
        )?)
    } else {
        None
    };
    let evidence = Evidence {
        source_revision: reference.clone(),
        acquisition_id: revision.acquisition_id.0,
        file_id: None,
        evidence_ref: None,
        catalog_generation: scope
            .as_ref()
            .map(|scope| scope.generation_ref())
            .transpose()
            .map_err(|error| StructureFactError::Graph(error.to_string()))?,
        artifact_id: None,
        parser: "structure.source".into(),
        parser_version: "1".into(),
        content_sha256: None,
        projection_sha256: None,
        locator: None,
        assertion_kind: "native_observation".into(),
        observed_at: None,
        request_started_at: None,
    };
    graph.node(
        format!("source:{}@{}", source.id.0, reference.revision),
        StructureNodeKind::SourceRevision,
        &source.name,
        json!({"sourceId": source.id.0, "revision": reference.revision, "acquisitionId": evidence.acquisition_id}),
    );
    super::backend::project(conn, root, case_id, source, state, graph)?;
    project_ceph(&ready.connection, source, &evidence, graph)?;
    if state == "ready" {
        project_artifacts(&ready.connection, &evidence, graph)?;
        let mut context = SourceReadContext::new_bound(
            &ready.connection,
            conn,
            root,
            scope.as_ref().expect("ready source scope").clone(),
        )
        .map_err(|error| StructureFactError::Graph(error.to_string()))?;
        project_files(&mut context, source, &ready.connection, &evidence, graph)?;
    }
    if let Some(scope) = scope {
        scope
            .validate_full()
            .map_err(|error| StructureFactError::Graph(error.to_string()))?;
    }
    revisions.require_current(&reference)?;
    Ok(())
}

fn project_artifacts(
    connection: &(impl persistence_source::SourceReadAccess + ?Sized),
    evidence: &Evidence,
    graph: &mut FactProjection,
) -> Result<(), StructureFactError> {
    let artifacts = ArtifactRepo::new(connection);
    let cursor_revision = artifacts.cursor_revision()?;
    artifacts.visit_by_family(Some("LinuxSystemConfig"), |artifact| {
        super::pve::project(&artifact, evidence, graph)
            .map_err(|error| DbError::System(error.to_string()))
    })?;
    let mut journal = super::journal::JournalIdentities::default();
    artifacts.visit_by_family(Some("LinuxJournal"), |artifact| {
        journal.observe(&artifact, evidence)
    })?;
    journal.project(evidence, graph)?;
    if artifacts.cursor_revision()? != cursor_revision {
        return Err(StructureFactError::Graph(
            "source artifacts changed during projection".into(),
        ));
    }
    Ok(())
}

fn project_ceph(
    conn: &(impl persistence_source::SourceReadAccess + ?Sized),
    source: &DataSource,
    evidence: &Evidence,
    graph: &mut FactProjection,
) -> Result<(), StructureFactError> {
    for inventory in CephOsdRepo::new(conn).find_by_data_source(&source.id.0)? {
        let scope = inventory
            .ceph_fsid
            .clone()
            .unwrap_or_else(|| evidence.acquisition_id.clone());
        let cluster = graph.entity(&scope, "ceph", &scope, "Ceph");
        let osd = graph.entity(&scope, "osd", &inventory.osd_uuid, &inventory.description);
        let mut evidence = evidence.clone();
        evidence.parser = "ceph.bluestore_inventory".into();
        evidence.locator = Some(inventory.id.clone());
        evidence.projection_sha256 = Some(hex::encode(Sha256::digest(
            inventory.sanitized_metadata_json.as_bytes(),
        )));
        graph.fact(
            &osd,
            Some(&cluster),
            "member_of",
            &evidence,
            json!({
                "fsid": inventory.ceph_fsid,
                "osdUuid": inventory.osd_uuid,
                "selectedLabelEpoch": inventory.selected_epoch,
                "labelHealth": inventory.label_health,
                "dataSourceId": source.id.0,
            }),
        )?;
    }
    Ok(())
}

fn project_files(
    context: &mut SourceReadContext<'_>,
    source: &DataSource,
    source_conn: &(impl persistence_source::SourceReadAccess + ?Sized),
    evidence: &Evidence,
    graph: &mut FactProjection,
) -> Result<(), StructureFactError> {
    let files = FileRepo::new(source_conn)
        .find_fact_candidates_or_visit_all(
            &source.id.0,
            &["product_uuid", "board_serial", "boot_id"],
            &["audit.log"],
            &["etc/kubernetes/"],
            MAX_FILES,
            |entry| entry.entry_type == EntryType::File && candidate(&entry.path),
        )
        .map_err(|error| {
            if error.to_string().contains("fact candidate bound exceeded") {
                DbError::System("structure evidence file bound exceeded".into())
            } else {
                error
            }
        })?;
    let mut total = 0;
    let mut host_files = Vec::new();
    for entry in files {
        if entry.size == Some(0) {
            continue;
        }
        let bytes = read_entry(context, &entry, &mut total)?;
        let mut evidence = evidence.clone();
        evidence
            .bind_file(Some(entry.id.clone()))
            .map_err(|error| StructureFactError::Graph(error.to_string()))?;
        evidence.content_sha256 = Some(hex::encode(Sha256::digest(&bytes)));
        evidence.locator = Some(entry.path.clone());
        evidence.parser = "structure.json".into();
        let path = super::model::normalized_path(&entry.path);
        if super::host::is_host_path(&path) {
            host_files.push((entry, bytes, evidence));
        } else {
            super::kubernetes::project_file(&path, &bytes, &evidence, graph)?;
        }
    }
    super::host::project(host_files, evidence, graph)
}

fn candidate(path: &str) -> bool {
    let path = super::model::normalized_path(path);
    super::host::is_host_path(&path)
        || matches!(
            crate::cluster_service::classify_kubernetes_path(&path),
            Some(crate::cluster_service::KubernetesArtifactKind::AuditLog)
        )
        || path.contains("/etc/kubernetes/") && path.ends_with(".json")
}

fn read_entry(
    context: &mut SourceReadContext<'_>,
    entry: &FileEntry,
    total: &mut u64,
) -> Result<Vec<u8>, StructureFactError> {
    let size = entry
        .size
        .ok_or_else(|| StructureFactError::Graph("evidence size is missing".into()))?;
    *total = total
        .checked_add(size)
        .ok_or_else(|| StructureFactError::Graph("evidence size overflow".into()))?;
    if size > MAX_FILE_BYTES || *total > MAX_SOURCE_BYTES {
        return Err(StructureFactError::Graph(
            "structure evidence byte bound exceeded".into(),
        ));
    }
    if entry.deleted || entry.encrypted {
        return Err(StructureFactError::Graph(
            "structure evidence requires an accessible live file".into(),
        ));
    }
    let mut bytes = Vec::with_capacity(size as usize);
    while (bytes.len() as u64) < size {
        let length = (size - bytes.len() as u64).min(1024 * 1024) as u32;
        let chunk = read_file_bytes_for_case(&mut *context, &entry.id, bytes.len() as u64, length)
            .map_err(|error| StructureFactError::Graph(error.to_string()))?;
        if chunk.len() != length as usize {
            return Err(StructureFactError::Graph(
                "structure evidence read is incomplete".into(),
            ));
        }
        bytes.extend_from_slice(&chunk);
    }
    if let Some(expected) = &entry.hash_sha256 {
        if hex::encode(Sha256::digest(&bytes)) != *expected {
            return Err(StructureFactError::Graph(
                "structure evidence digest changed".into(),
            ));
        }
    }
    Ok(bytes)
}
