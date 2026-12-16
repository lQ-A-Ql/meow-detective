use std::{collections::BTreeMap, path::Path};

use domain::structure::{RunKey, StructureSubmission};
use persistence_sqlite::repositories::{ManifestHandoff, StructureLifecycleRepo, StructureRunRepo};
use sha2::{Digest, Sha256};

use super::StructureImportError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManifestRecoveryState {
    NotRequired,
    AlreadyWritten,
    Recovered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ManifestRecoveryFailure {
    #[error("the persisted import submission is invalid")]
    InvalidSubmission,
    #[error("the required import manifest handoff is missing")]
    MissingHandoff,
    #[error("the import manifest handoff does not match its persisted membership")]
    InvalidMembership,
    #[error("the persisted import manifest payload is invalid")]
    InvalidPayload,
    #[error("the import manifest destination is invalid")]
    InvalidDestination,
    #[error("the import manifest destination contains different bytes")]
    DestinationConflict,
    #[error("the import manifest could not be written")]
    WriteUnavailable,
}

#[derive(Debug, Default)]
pub struct ManifestRecoveryReport {
    pub recovered: u64,
    pub failed: u64,
    pub by_run: BTreeMap<String, Result<ManifestRecoveryState, ManifestRecoveryFailure>>,
}

pub fn recover_pending_manifests(
    connection: &(impl persistence_sqlite::CaseWriteAccess + ?Sized),
    case_root: &Path,
    case_id: &str,
) -> Result<ManifestRecoveryReport, StructureImportError> {
    let repository = StructureLifecycleRepo::new(connection);
    let mut after = String::new();
    let mut report = ManifestRecoveryReport::default();
    loop {
        let pending = repository.list_pending_manifests(case_id, &after)?;
        if pending.is_empty() {
            return Ok(report);
        }
        for handoff in pending {
            after.clone_from(&handoff.run_id);
            let key = RunKey {
                case_id: case_id.into(),
                run_id: handoff.run_id,
            };
            let outcome = match recover_run_manifest(connection, case_root, &key) {
                Ok(state) => {
                    report.recovered += 1;
                    Ok(state)
                }
                Err(StructureImportError::Manifest(failure)) => {
                    report.failed += 1;
                    Err(failure)
                }
                Err(error) => return Err(error),
            };
            report.by_run.insert(key.run_id, outcome);
        }
    }
}

pub fn recover_run_manifest(
    connection: &(impl persistence_sqlite::CaseWriteAccess + ?Sized),
    case_root: &Path,
    key: &RunKey,
) -> Result<ManifestRecoveryState, StructureImportError> {
    let repository = StructureLifecycleRepo::new(connection);
    let handoff = repository.find_manifest(&key.case_id, &key.run_id)?;
    if handoff
        .as_ref()
        .is_some_and(|handoff| handoff.status == "written")
    {
        return Ok(ManifestRecoveryState::AlreadyWritten);
    }
    let required = persisted_import_set(connection, key);
    let Some(handoff) = handoff else {
        return if required?.is_some() {
            Err(ManifestRecoveryFailure::MissingHandoff.into())
        } else {
            Ok(ManifestRecoveryState::NotRequired)
        };
    };
    let outcome = match required {
        Ok(required) => recover_handoff(case_root, &handoff, required.as_deref()),
        Err(StructureImportError::Manifest(failure)) => Err(failure),
        Err(error) => return Err(error),
    };
    match outcome {
        Ok(()) => {
            repository.mark_manifest_written(&key.case_id, &key.run_id)?;
            Ok(ManifestRecoveryState::Recovered)
        }
        Err(failure) => {
            repository.mark_manifest_failed(&key.case_id, &key.run_id, &failure.to_string())?;
            Err(failure.into())
        }
    }
}

fn persisted_import_set(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    key: &RunKey,
) -> Result<Option<String>, StructureImportError> {
    let record = StructureRunRepo::new(connection)
        .get(key)
        .map_err(|error| match error {
            persistence_sqlite::repositories::RunRepoError::Database(error) => {
                StructureImportError::Database(error)
            }
            _ => ManifestRecoveryFailure::InvalidSubmission.into(),
        })?
        .ok_or(ManifestRecoveryFailure::InvalidSubmission)?;
    let submission: StructureSubmission =
        serde_json::from_value(record.registration.request.payload)
            .map_err(|_| ManifestRecoveryFailure::InvalidSubmission)?;
    if submission.case_id != key.case_id
        || submission
            .fingerprint()
            .map_err(|_| ManifestRecoveryFailure::InvalidSubmission)?
            != record.registration.request.request_sha256
    {
        return Err(ManifestRecoveryFailure::InvalidSubmission.into());
    }
    let mut required = None;
    if let Some(options) = submission.import_options {
        for source in options.sources {
            if let Some(member) = source.import_set {
                if required.as_ref().is_some_and(|set| set != &member.id) {
                    return Err(ManifestRecoveryFailure::InvalidMembership.into());
                }
                required = Some(member.id);
            }
        }
    }
    Ok(required)
}

fn recover_handoff(
    case_root: &Path,
    handoff: &ManifestHandoff,
    required: Option<&str>,
) -> Result<(), ManifestRecoveryFailure> {
    if required != Some(handoff.import_set_id.as_str())
        || uuid::Uuid::parse_str(&handoff.import_set_id).is_err()
    {
        return Err(ManifestRecoveryFailure::InvalidMembership);
    }
    let payload = handoff.manifest_payload.as_bytes();
    if hex::encode(Sha256::digest(payload)) != handoff.manifest_sha256 {
        return Err(ManifestRecoveryFailure::InvalidPayload);
    }
    let path = case_root
        .join("import-sets")
        .join(&handoff.import_set_id)
        .join("import-set-manifest.json");
    persistence_source::control::safe_case_managed_destination(case_root, &path)
        .map_err(|_| ManifestRecoveryFailure::InvalidDestination)?;
    match std::fs::read(&path) {
        Ok(bytes) if bytes == payload => {
            source_reconstruction::cluster_service::validate_linux_evidence_set_manifest(
                case_root,
                &handoff.import_set_id,
            )
            .map_err(|_| ManifestRecoveryFailure::InvalidPayload)
        }
        Ok(_) => Err(ManifestRecoveryFailure::DestinationConflict),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            source_reconstruction::cluster_service::write_linux_evidence_set_manifest_payload(
                case_root,
                &handoff.import_set_id,
                payload,
            )
            .map(|_| ())
            .map_err(|error| match error {
                source_reconstruction::cluster_service::ClusterServiceError::Io(error)
                    if error.kind() == std::io::ErrorKind::AlreadyExists =>
                {
                    ManifestRecoveryFailure::DestinationConflict
                }
                source_reconstruction::cluster_service::ClusterServiceError::Json(_)
                | source_reconstruction::cluster_service::ClusterServiceError::InvalidClusterId => {
                    ManifestRecoveryFailure::InvalidPayload
                }
                _ => ManifestRecoveryFailure::WriteUnavailable,
            })
        }
        Err(_) => Err(ManifestRecoveryFailure::WriteUnavailable),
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
