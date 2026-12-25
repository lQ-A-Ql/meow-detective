//! Compile multi-file systemd evidence before single-file checkpoint decisions.
use super::{CandidateReadResult, ExtractionOutcome};
use crate::analysis_service::{
    cancellation::ensure_not_cancelled,
    candidates::{EvidenceCandidate, PreparationCatalog},
    error::AnalysisServiceError,
};
use artifacts_linux::{LinuxArtifactError, LinuxServiceUnit, SystemdUnitCatalog, SystemdUnitFile};
use domain::{DataSourceId, FileEntryId};
use persistence_source::repositories::SystemdCatalogRow;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::atomic::AtomicBool,
};

#[derive(Default)]
pub(super) struct SystemdPreload {
    markers: BTreeMap<String, (u64, bool)>,
    files: HashMap<String, PreparedFile>,
    pub(super) identities: HashMap<String, String>,
}
#[derive(Default)]
struct PreparedFile {
    units: Vec<(LinuxServiceUnit, serde_json::Value)>,
    warnings: Vec<String>,
    errors: Vec<(String, String)>,
}
type Scope = (String, Option<u32>);
mod inputs;
impl SystemdPreload {
    pub(super) fn annotate(&self, candidates: &mut [EvidenceCandidate]) {
        for candidate in candidates {
            if let Some(identity) = self.identities.get(&candidate.file_id.0) {
                candidate.content_identity = identity.clone();
            }
        }
    }
    pub(super) fn outcome(&self, candidate: &EvidenceCandidate) -> Option<ExtractionOutcome> {
        let file = self.files.get(&candidate.file_id.0)?;
        let mut outcome = ExtractionOutcome {
            warnings: file.warnings.clone(),
            ..Default::default()
        };
        for (unit, references) in &file.units {
            super::linux::append_resolved_unit(candidate, unit, &mut outcome);
            if let Some(artifact) = outcome.artifacts.last_mut() {
                artifact
                    .attrs
                    .insert("sourceFiles".into(), references.clone());
                artifact
                    .attrs
                    .insert("systemdSchemaVersion".into(), 2.into());
            }
        }
        for (name, message) in &file.errors {
            let mut attrs = crate::analysis_service::artifact_builders::base_attrs(candidate);
            attrs.insert("configKind".into(), "systemdServiceUnit".into());
            attrs.insert("name".into(), name.clone().into());
            attrs.insert("state".into(), "unknown".into());
            attrs.insert("systemdSchemaVersion".into(), 2.into());
            attrs.insert("diagnostic".into(), message.clone().into());
            outcome
                .artifacts
                .push(crate::analysis_service::artifact_builders::make_artifact(
                    "LinuxSystemConfig",
                    format!("systemd unit: {name}"),
                    "systemd unit could not be resolved".into(),
                    candidate,
                    "linux.systemd_unit",
                    attrs,
                ));
        }
        Some(outcome)
    }
    pub(super) fn persist_markers(
        &self,
        conn: &mut persistence_source::SourceWriteSession,
    ) -> Result<(), AnalysisServiceError> {
        persistence_source::repositories::SourceMetaRepo::new(conn)
            .read("data_source_id")?
            .filter(|identity| !identity.is_empty())
            .ok_or_else(|| {
                AnalysisServiceError::InvalidInput("source identity is missing".into())
            })?;
        conn.with_immediate_tx(|tx| -> Result<(), AnalysisServiceError> {
            let metadata = persistence_source::repositories::SourceMetaRepo::new(tx);
            for (source, (count, complete)) in &self.markers {
                metadata.write(
                    &format!("systemd.inventory:{source}"),
                    &serde_json::json!({"schemaVersion":2,"unitCount":count,"complete":complete,"generatedAt":chrono::Utc::now().to_rfc3339()}).to_string(),
                )?;
            }
            Ok(())
        })
    }
}
pub(super) fn prepare(
    catalog: &PreparationCatalog,
    candidates: &[EvidenceCandidate],
    cancel: &AtomicBool,
    read: &mut impl FnMut(&EvidenceCandidate, usize) -> CandidateReadResult,
    max_workers: Option<usize>,
) -> Result<SystemdPreload, AnalysisServiceError> {
    let selected = candidates
        .iter()
        .filter(|candidate| {
            super::linux::is_systemd_unit_path(
                &crate::analysis_service::candidates::normalize_evidence_path(&candidate.path),
            )
        })
        .map(|candidate| candidate.data_source_id.clone())
        .collect::<BTreeSet<_>>();
    let mut groups = BTreeMap::<Scope, BTreeMap<String, SystemdCatalogRow>>::new();
    for record in catalog.records() {
        ensure_not_cancelled(cancel)?;
        let path = record.path.replace('\\', "/").to_ascii_lowercase();
        if !selected.contains(&record.data_source_id)
            || record.deleted
            || record.entry_type != persistence_source::store::CatalogEntryType::File
            || record
                .unix_mode
                .is_some_and(|mode| !matches!(mode & 0o170000, 0 | 0o100000 | 0o120000))
            || !crate::analysis_service::candidates::preparation::is_systemd_dependency_path(&path)
        {
            continue;
        }
        let row = SystemdCatalogRow {
            file_id: record.id.clone(),
            source_id: record.data_source_id.clone(),
            partition_index: record.partition_index,
            path: record.path.clone(),
            name: record.name.clone(),
            size: record.size.unwrap_or_default(),
            unix_mode: record.unix_mode,
            encrypted: record.encrypted.unwrap_or(true),
        };
        let group = groups
            .entry((row.source_id.clone(), row.partition_index))
            .or_default();
        if group.len() >= 32768 {
            return Err(AnalysisServiceError::Unsupported(
                "systemd catalog exceeds 32768 entries per source partition".into(),
            ));
        }
        group.insert(unit_path(&row), row);
    }
    let mut preload = SystemdPreload::default();
    for (_, rows) in groups {
        ensure_not_cancelled(cancel)?;
        prepare_scope(&rows, cancel, read, &mut preload, max_workers)?;
    }
    Ok(preload)
}
fn prepare_scope(
    rows: &BTreeMap<String, SystemdCatalogRow>,
    cancel: &AtomicBool,
    read: &mut impl FnMut(&EvidenceCandidate, usize) -> CandidateReadResult,
    preload: &mut SystemdPreload,
    max_workers: Option<usize>,
) -> Result<(), AnalysisServiceError> {
    let cache = inputs::prepare(rows, cancel, read, max_workers)?;
    {
        let mut read_file = |path: &str, maximum: usize| -> Result<Vec<u8>, LinuxArtifactError> {
            cache.read(path, maximum)
        };
        for row in rows.values() {
            preload.files.entry(row.file_id.clone()).or_default();
        }
        let catalog = SystemdUnitCatalog::new(rows.iter().map(|(path, row)| {
            SystemdUnitFile {
                path: path.clone(),
                is_symlink: row
                    .unix_mode
                    .is_some_and(|mode| mode & 0o170000 == 0o120000),
            }
        }));
        let catalog =
            catalog.map_err(|error| AnalysisServiceError::Unsupported(error.to_string()))?;
        compile_units(rows, &catalog, &mut read_file, preload, cancel)?;
    }
    let mut fingerprint = blake3::Hasher::new();
    fingerprint.update(b"systemd-preload-blake3-v1\0");
    fingerprint.update(&(cache.bytes.len() as u64).to_le_bytes());
    for (path, bytes) in cache.bytes {
        hash_field(&mut fingerprint, path.as_bytes());
        hash_field(&mut fingerprint, &bytes);
    }
    fingerprint.update(&(rows.len() as u64).to_le_bytes());
    for (path, row) in rows {
        hash_field(&mut fingerprint, path.as_bytes());
        hash_field(&mut fingerprint, row.file_id.as_bytes());
        fingerprint.update(&row.size.to_le_bytes());
        fingerprint.update(&[u8::from(row.unix_mode.is_some()), u8::from(row.encrypted)]);
        fingerprint.update(&row.unix_mode.unwrap_or_default().to_le_bytes());
    }
    let revision = fingerprint.finalize().to_hex().to_string();
    for row in rows.values() {
        preload
            .identities
            .insert(row.file_id.clone(), revision.clone());
    }
    if let Some(source) = rows.values().next().map(|row| row.source_id.clone()) {
        let count = rows
            .values()
            .filter_map(|row| preload.files.get(&row.file_id))
            .map(|file| (file.units.len() + file.errors.len()) as u64)
            .sum::<u64>();
        let complete = rows
            .values()
            .filter_map(|row| preload.files.get(&row.file_id))
            .all(|file| file.warnings.is_empty() && file.errors.is_empty());
        let marker = preload.markers.entry(source).or_insert((0, true));
        marker.0 += count;
        marker.1 &= complete;
    }
    Ok(())
}
fn hash_field(hasher: &mut blake3::Hasher, bytes: &[u8]) {
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
}

fn unit_path(row: &SystemdCatalogRow) -> String {
    infrastructure::paths::evidence_relative_unix_path(&row.path)
}
fn reader_candidate(row: &SystemdCatalogRow) -> EvidenceCandidate {
    EvidenceCandidate {
        file_id: FileEntryId(row.file_id.clone()),
        data_source_id: row.source_id.clone(),
        partition_index: row.partition_index.map(|index| index as usize),
        path: row.path.clone(),
        size: row.size,
        catalog_confirms_empty: false,
        encrypted: row.encrypted,
        content_identity: String::new(),
        companions: Vec::new(),
        evidence_kind: "systemd".into(),
        parser: "linux.systemd_unit".into(),
        category: "LinuxArtifacts".into(),
        modified_at: None,
    }
}
fn parse_error(message: &str) -> LinuxArtifactError {
    LinuxArtifactError::ParseError {
        parser: "systemd.unit",
        message: message.into(),
    }
}

fn compile_units(
    rows: &BTreeMap<String, SystemdCatalogRow>,
    catalog: &SystemdUnitCatalog,
    read_file: &mut impl FnMut(&str, usize) -> Result<Vec<u8>, LinuxArtifactError>,
    preload: &mut SystemdPreload,
    cancel: &AtomicBool,
) -> Result<(), AnalysisServiceError> {
    let links = catalog.prepare_links(&mut *read_file);
    let mut seen = BTreeSet::new();
    let mut output_bytes = 0usize;
    for name in catalog.unit_names() {
        ensure_not_cancelled(cancel)?;
        match catalog.resolve_with_links(&name, &links, &mut *read_file) {
            Ok(unit) => {
                if !seen.insert(unit.name.clone()) {
                    continue;
                }
                let owner = std::iter::once(&unit.unit_file)
                    .chain(unit.source_paths.iter())
                    .filter_map(|path| rows.get(path))
                    .find(|row| {
                        super::linux::is_systemd_unit_path(
                            &crate::analysis_service::candidates::normalize_evidence_path(
                                &row.path,
                            ),
                        )
                    });
                let Some(owner) = owner else {
                    return Err(AnalysisServiceError::Extraction(
                        "systemd owner is outside source catalog".into(),
                    ));
                };
                let references=serde_json::Value::Array(unit.source_paths.iter().filter_map(|path|rows.get(path)).map(|row|serde_json::json!({"fileId":persistence_source::control::encode_source_scoped_id(&DataSourceId(row.source_id.clone()),&row.file_id),"path":row.path})).collect());
                output_bytes = output_bytes.saturating_add(
                    unit.exec_start
                        .iter()
                        .chain(&unit.exec_stop)
                        .map(String::len)
                        .sum::<usize>(),
                );
                if output_bytes > 64 * 1024 * 1024 {
                    preload
                        .files
                        .entry(owner.file_id.clone())
                        .or_default()
                        .errors
                        .push((unit.name.clone(), "compiled metadata exceeds limit".into()));
                    preload
                        .files
                        .entry(owner.file_id.clone())
                        .or_default()
                        .warnings
                        .push("systemd compiled metadata exceeds the 64 MiB budget".into());
                    continue;
                }
                preload
                    .files
                    .entry(owner.file_id.clone())
                    .or_default()
                    .units
                    .push((unit, references));
            }
            Err(error) => {
                if let Some(owner) = rows.values().find(|row| {
                    row.name == name
                        && super::linux::is_systemd_unit_path(
                            &crate::analysis_service::candidates::normalize_evidence_path(
                                &row.path,
                            ),
                        )
                }) {
                    preload
                        .files
                        .entry(owner.file_id.clone())
                        .or_default()
                        .errors
                        .push((name.clone(), error.to_string()));
                    preload
                        .files
                        .entry(owner.file_id.clone())
                        .or_default()
                        .warnings
                        .push(format!("{}: {error}", owner.path));
                }
            }
        }
    }
    Ok(())
}
