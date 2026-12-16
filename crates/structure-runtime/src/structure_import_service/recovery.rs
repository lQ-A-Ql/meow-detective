use sha2::{Digest, Sha256};
use std::path::Path;

use super::StructureImportError;
use persistence_sqlite::repositories::structure_lifecycle_repo::StructureLifecycleRepo;

pub fn recover_pending_manifests(
    connection: &(impl persistence_sqlite::CaseWriteAccess + ?Sized),
    case_root: &Path,
    case_id: &str,
) -> Result<u64, StructureImportError> {
    let repository = StructureLifecycleRepo::new(connection);
    let mut after = String::new();
    let mut recovered = 0;
    loop {
        let pending = repository.list_pending_manifests(case_id, &after)?;
        if pending.is_empty() {
            return Ok(recovered);
        }
        for handoff in &pending {
            let payload = handoff.manifest_payload.as_bytes();
            if hex::encode(Sha256::digest(payload)) != handoff.manifest_sha256 {
                return Err(StructureImportError::InputSettings);
            }
            if handoff.import_set_id.parse::<uuid::Uuid>().is_err() {
                return Err(StructureImportError::InputSettings);
            }
            let path = case_root
                .join("import-sets")
                .join(&handoff.import_set_id)
                .join("import-set-manifest.json");
            persistence_source::control::path_safety::safe_case_managed_destination(
                case_root, &path,
            )?;
            if path.exists() {
                if std::fs::read(&path)
                    .map_err(source_reconstruction::cluster_service::ClusterServiceError::from)?
                    != payload
                {
                    return Err(StructureImportError::InputSettings);
                }
            } else {
                source_reconstruction::cluster_service::write_linux_evidence_set_manifest_payload(
                    case_root,
                    &handoff.import_set_id,
                    payload,
                )?;
            }
            repository.mark_manifest_written(case_id, &handoff.run_id)?;
            after.clone_from(&handoff.run_id);
            recovered += 1;
        }
    }
}

pub fn request_identity(
    request: &super::StructureImportRequest<'_, impl persistence_sqlite::CaseReadAccess + ?Sized>,
) -> Result<String, StructureImportError> {
    use serde::Serialize;
    #[derive(Serialize)]
    struct Input<'a> {
        path: &'a std::path::Path,
        name: &'a str,
        kind: String,
        platform: &'a str,
        profile: Option<&'a str>,
        existing_source: Option<&'a str>,
        set: Option<(u32, u32)>,
    }
    let inputs = request
        .sources
        .iter()
        .map(|source| Input {
            path: &source.source_path,
            name: &source.source_name,
            kind: source.kind.to_string(),
            platform: source.platform.as_storage_str(),
            profile: source.profile.as_deref(),
            existing_source: source
                .existing_data_source_id
                .as_ref()
                .map(|source| source.0.as_str()),
            set: source
                .import_set
                .as_ref()
                .map(|set| (set.member_index, set.member_count)),
        })
        .collect::<Vec<_>>();
    Ok(domain::structure::canonical_identity_digest(
        "structure-import-request-v2",
        &(
            &request.case_id.0,
            request.client_request_key,
            inputs,
            format!("{:?}", request.analysis_mode).to_ascii_lowercase(),
            request.max_import_workers,
            request.max_analysis_workers,
            request
                .evidence_set
                .map(|plan| (&plan.root_path, &plan.import_set_name)),
        ),
    )?)
}
