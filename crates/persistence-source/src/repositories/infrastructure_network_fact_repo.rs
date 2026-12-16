//! Source-scoped network configuration artifact queries.

use persistence_sqlite::{DbError, DbResult};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InfrastructureNetworkConfigRow {
    pub artifact_id: String,
    pub file_id: String,
    pub evidence_ref: domain::evidence_lineage::EvidenceRef,
    pub source_path: String,
    pub line_number: u64,
    pub line: String,
}

pub struct InfrastructureNetworkFactRepo;

impl InfrastructureNetworkFactRepo {
    pub fn list_source_config_rows(
        access: &(impl crate::session::SourceReadAccess + ?Sized),
        generation: &domain::evidence_lineage::GenerationRef,
        limit: usize,
    ) -> DbResult<Vec<InfrastructureNetworkConfigRow>> {
        let source_conn = crate::session::read_conn(access);
        if crate::detail::source_id_raw(source_conn)?.is_none() {
            return Err(persistence_sqlite::DbError::System(
                "source identity is missing".into(),
            ));
        }
        Self::list_native_source_config_rows(access, generation, limit)
    }

    fn list_native_source_config_rows(
        access: &(impl crate::session::SourceReadAccess + ?Sized),
        generation: &domain::evidence_lineage::GenerationRef,
        limit: usize,
    ) -> DbResult<Vec<InfrastructureNetworkConfigRow>> {
        let source_conn = crate::session::read_conn(access);
        let source_id = crate::detail::source_id_raw(source_conn)?
            .ok_or_else(|| DbError::System("source identity is missing".into()))?;
        if generation.source_revision().source_id != source_id {
            return Err(DbError::System(
                "network catalog generation belongs to another source".into(),
            ));
        }
        let store = crate::runtime::require_source_store_from_access_raw(access)?;
        let repository =
            persistence_fjall::ArtifactRecordStore::from_source_store((*store).clone());
        let snapshot = repository.read_snapshot();
        let mut cursor = None;
        let mut rows = Vec::with_capacity(limit.min(512));
        loop {
            persistence_sqlite::read_operation::ensure_active()?;
            let page = repository
                .list_by_type(
                    &snapshot,
                    &source_id,
                    "LinuxSystemConfig",
                    cursor.as_deref(),
                    persistence_fjall::ScanDirection::Forward,
                    512,
                )
                .map_err(|error| DbError::System(error.to_string()))?;
            for record in page.records {
                let artifact = super::artifact_repo::decode_fjall_artifact(record)?;
                let Some(file_id) = artifact.source_object_id.map(|id| id.0) else {
                    continue;
                };
                if artifact
                    .attrs
                    .get("overlayContext")
                    .is_some_and(|value| !value.is_null())
                {
                    continue;
                }
                let source_path = artifact
                    .attrs
                    .get("sourcePath")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default();
                if !network_config_path(source_path) {
                    continue;
                }
                rows.push(InfrastructureNetworkConfigRow {
                    artifact_id: artifact.id.0,
                    evidence_ref: domain::evidence_lineage::EvidenceRef::file(
                        generation.clone(),
                        domain::FileEntryId(file_id.clone()),
                    )
                    .map_err(|error| DbError::System(error.to_string()))?,
                    file_id,
                    source_path: source_path.to_owned(),
                    line_number: artifact
                        .attrs
                        .get("lineNumber")
                        .and_then(serde_json::Value::as_u64)
                        .unwrap_or_default(),
                    line: artifact
                        .attrs
                        .get("line")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                });
                if rows.len() == limit {
                    return Ok(rows);
                }
            }
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
        Ok(rows)
    }
}

fn network_config_path(path: &str) -> bool {
    let path = path.replace('\\', "/").to_ascii_lowercase();
    [
        "/etc/hosts",
        "/etc/resolv.conf",
        "/etc/network/interfaces",
        "/etc/pve/corosync.conf",
        "/etc/corosync/corosync.conf",
        "/etc/pve/.version",
        "/etc/debian_version",
    ]
    .iter()
    .any(|suffix| path == *suffix || path.ends_with(suffix))
}
