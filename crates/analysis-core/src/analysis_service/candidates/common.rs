use super::linux::LinuxKernelCatalog;
use super::{evidence_category_defs, UNSUPPORTED_MACOS_CATEGORY};
use crate::analysis_service::cancellation::ensure_not_cancelled;
use crate::analysis_service::error::AnalysisServiceError;
use domain::{FileEncryptionStatus, FileEntry, FileEntryId};
use persistence_source::store::{CatalogEntryType, FileEntryRecord};
use persistence_source::SourceReadAccess;
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;

pub(super) mod catalog;
mod linux_page;
pub use linux_page::{linux_evidence_candidate, linux_evidence_candidate_page, LinuxCandidatePage};
mod path_matching;
pub(crate) use super::identity::candidate_content_identity;
use super::PreparationCatalog;
use catalog::collect_file_entries_from_fjall;
pub(crate) use catalog::visit_catalog_records_from_fjall;

pub(crate) use path_matching::evidence_path_matches;
pub(crate) use path_matching::evidence_relative_path;
pub use path_matching::normalize_evidence_path;
pub(super) use path_matching::EvidencePathPattern;

pub use super::definitions::EvidenceCategoryDef;
pub(crate) use super::definitions::IMAGE_METADATA_CATEGORY_DEF;
pub(super) use super::definitions::{
    EvidenceDiscovery, EMAIL_CATEGORY_DEF, FILE_TYPE_INVENTORY_CATEGORY_DEF,
};

pub(crate) fn ensure_supported_analysis_categories(
    categories: &[&str],
) -> Result<(), AnalysisServiceError> {
    if categories.iter().any(|category| {
        category
            .trim()
            .eq_ignore_ascii_case(UNSUPPORTED_MACOS_CATEGORY)
    }) {
        return Err(AnalysisServiceError::Unsupported(
            UNSUPPORTED_MACOS_CATEGORY.to_string(),
        ));
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct EvidenceCompanion {
    pub file_id: FileEntryId,
    pub path: String,
    pub size: u64,
    pub encrypted: bool,
    pub content_identity: String,
}

#[derive(Debug, Clone)]
pub struct EvidenceCandidate {
    pub file_id: FileEntryId,
    pub data_source_id: String,
    pub partition_index: Option<usize>,
    pub path: String,
    pub size: u64,
    pub encrypted: bool,
    pub content_identity: String,
    pub companions: Vec<EvidenceCompanion>,
    /// True only when the catalog explicitly records a zero-length file.
    pub catalog_confirms_empty: bool,
    pub evidence_kind: String,
    pub parser: String,
    pub category: String,
    /// File-entry mtime; anchors year-less log timestamps (classic syslog,
    /// sudo/auth lines) to the evidence timeframe.
    pub modified_at: Option<chrono::DateTime<chrono::Utc>>,
}

pub(crate) struct EvidenceCandidateDiscovery {
    pub(crate) candidates: HashMap<String, Vec<EvidenceCandidate>>,
    pub(crate) linux_kernel_catalog: Option<LinuxKernelCatalog>,
    pub(crate) preparation: PreparationCatalog,
}

pub(crate) use super::discovery::magic_probe_candidate;

pub fn collect_file_entries(
    conn: &(impl SourceReadAccess + ?Sized),
) -> Result<Vec<FileEntry>, AnalysisServiceError> {
    collect_file_entries_from_fjall(conn)
}

pub fn discover_evidence_candidates(
    conn: &(impl SourceReadAccess + ?Sized),
) -> Result<HashMap<String, Vec<EvidenceCandidate>>, AnalysisServiceError> {
    let cancel_token = AtomicBool::new(false);
    discover_evidence_candidates_with_definitions(
        conn,
        evidence_category_defs(),
        &cancel_token,
        &mut |_| Ok(None),
        &mut |_| {},
    )
    .map(|discovery| discovery.candidates)
}

fn discover_evidence_candidates_with_definitions(
    conn: &(impl SourceReadAccess + ?Sized),
    definitions: &[EvidenceCategoryDef],
    cancel_token: &AtomicBool,
    probe: &mut dyn FnMut(&FileEntryRecord) -> Result<Option<&'static str>, String>,
    progress: &mut dyn FnMut(u64),
) -> Result<EvidenceCandidateDiscovery, AnalysisServiceError> {
    let mut discovery = CandidateDiscovery::new(definitions, probe);
    let mut records = 0u64;
    visit_catalog_records_from_fjall(conn, |entry| {
        discovery.visit_entry(entry, cancel_token)?;
        records += 1;
        if records.is_multiple_of(512) {
            progress(records);
        }
        Ok(())
    })?;
    progress(records);
    discovery.finish(cancel_token)
}

use super::discovery::{MagicDiscovery, MagicProbe};

struct CandidateDiscovery<'a, 'p> {
    definitions: &'a [EvidenceCategoryDef],
    candidates: HashMap<String, Vec<EvidenceCandidate>>,
    companions: super::companion_index::CompanionIndex,
    requires_companions: bool,
    linux_kernel_catalog: Option<LinuxKernelCatalog>,
    preparation: PreparationCatalog,
    magic: MagicDiscovery<'p>,
}

impl<'a, 'p> CandidateDiscovery<'a, 'p> {
    fn new(definitions: &'a [EvidenceCategoryDef], probe: MagicProbe<'p>) -> Self {
        Self {
            definitions,
            candidates: definitions
                .iter()
                .map(|definition| (definition.category.to_string(), Vec::new()))
                .collect(),
            companions: super::companion_index::CompanionIndex::default(),
            requires_companions: definitions
                .iter()
                .any(|definition| matches!(definition.category, "Registry" | "BrowserHistory")),
            linux_kernel_catalog: definitions
                .iter()
                .any(|definition| definition.category == "LinuxArtifacts")
                .then(LinuxKernelCatalog::default),
            preparation: PreparationCatalog::default(),
            magic: MagicDiscovery::new(definitions, probe),
        }
    }

    fn visit_entry(
        &mut self,
        entry: FileEntryRecord,
        cancel_token: &AtomicBool,
    ) -> Result<(), AnalysisServiceError> {
        ensure_not_cancelled(cancel_token)?;
        self.preparation.observe(&entry)?;
        if entry.entry_type != CatalogEntryType::File {
            return Ok(());
        }
        let normalized = normalize_evidence_path(&entry.path);
        if let Some(catalog) = &mut self.linux_kernel_catalog {
            super::linux::observe_kernel_paths(&normalized, catalog);
        }
        let matches_candidate = self
            .definitions
            .iter()
            .any(|definition| super::discovery::path_discovery_matches(definition, &normalized));
        let matches_companion = self.requires_companions
            && super::companion_index::CompanionIndex::matches(&entry.path);
        let magic_file_type = if matches_candidate {
            None
        } else {
            self.magic.probe(&entry)
        };
        if matches_candidate || magic_file_type.is_some() || matches_companion {
            self.record_candidate(
                entry,
                normalized,
                matches_candidate,
                magic_file_type,
                matches_companion,
                cancel_token,
            )?;
        }
        Ok(())
    }

    fn record_candidate(
        &mut self,
        entry: FileEntryRecord,
        normalized: String,
        matches_candidate: bool,
        magic_file_type: Option<&'static str>,
        matches_companion: bool,
        cancel_token: &AtomicBool,
    ) -> Result<(), AnalysisServiceError> {
        let partition_index = entry.partition_index.map(|value| value as usize);
        let encryption_status = match entry.encrypted {
            None => FileEncryptionStatus::Unknown,
            Some(true) => FileEncryptionStatus::Encrypted,
            Some(false) => FileEncryptionStatus::Clear,
        };
        let file_id = entry.id;
        let data_source_id = entry.data_source_id;
        let path = entry.path;
        let size = entry.size.unwrap_or_default();
        let encrypted = encryption_status.blocks_content();
        let content_identity = candidate_content_identity(
            &file_id,
            &data_source_id,
            partition_index,
            &path,
            size,
            encryption_status,
            [
                entry.created.map(|value| value.to_rfc3339()),
                entry.modified.map(|value| value.to_rfc3339()),
                entry.accessed.map(|value| value.to_rfc3339()),
                entry.changed.map(|value| value.to_rfc3339()),
                entry.hash_sha256,
            ],
        );
        if matches_companion {
            self.companions.insert(
                &data_source_id,
                partition_index,
                EvidenceCompanion {
                    file_id: FileEntryId(file_id.clone()),
                    path: path.clone(),
                    size,
                    encrypted,
                    content_identity: content_identity.clone(),
                },
            );
        }
        if matches_candidate || magic_file_type.is_some() {
            add_matching_candidates(
                &mut self.candidates,
                self.definitions,
                &normalized,
                magic_file_type,
                CandidateRow {
                    file_id: &file_id,
                    data_source_id: &data_source_id,
                    partition_index,
                    path: &path,
                    size,
                    encrypted,
                    content_identity: &content_identity,
                    modified_at: entry.modified,
                    unix_mode: entry.unix_mode,
                    catalog_confirms_empty: entry.size == Some(0),
                },
                cancel_token,
            )?;
        }
        Ok(())
    }

    fn finish(
        mut self,
        cancel_token: &AtomicBool,
    ) -> Result<EvidenceCandidateDiscovery, AnalysisServiceError> {
        for category in ["Registry", "BrowserHistory"] {
            if let Some(group) = self.candidates.get_mut(category) {
                for candidate in group {
                    ensure_not_cancelled(cancel_token)?;
                    self.companions.attach(candidate)?;
                }
            }
        }
        ensure_not_cancelled(cancel_token)?;
        self.magic.log_summary();
        Ok(EvidenceCandidateDiscovery {
            candidates: self.candidates,
            linux_kernel_catalog: self.linux_kernel_catalog,
            preparation: self.preparation,
        })
    }
}

struct CandidateRow<'a> {
    catalog_confirms_empty: bool,
    unix_mode: Option<u32>,
    file_id: &'a str,
    data_source_id: &'a str,
    partition_index: Option<usize>,
    path: &'a str,
    size: u64,
    encrypted: bool,
    content_identity: &'a str,
    modified_at: Option<chrono::DateTime<chrono::Utc>>,
}

fn add_matching_candidates(
    candidates: &mut HashMap<String, Vec<EvidenceCandidate>>,
    definitions: &[EvidenceCategoryDef],
    normalized: &str,
    magic_file_type: Option<&'static str>,
    row: CandidateRow<'_>,
    cancel_token: &AtomicBool,
) -> Result<(), AnalysisServiceError> {
    for definition in definitions {
        ensure_not_cancelled(cancel_token)?;
        if !super::discovery::definition_matches(definition, normalized, magic_file_type) {
            continue;
        }
        if definition.category == "LinuxArtifacts"
            && row
                .unix_mode
                .is_some_and(|mode| mode & 0o170000 == 0o120000)
            && crate::analysis_service::extraction::is_linux_ssh_content_path(normalized)
        {
            // An offline symlink stores a target path, not SSH config/key
            // bytes. Keep the link in the catalog without following it here.
            tracing::debug!(
                file_id = row.file_id,
                "SSH content candidate is a symbolic link"
            );
            continue;
        }
        let (evidence_kind, parser) = candidate_kind_and_parser(definition, normalized);
        candidates
            .entry(definition.category.to_string())
            .or_default()
            .push(EvidenceCandidate {
                file_id: FileEntryId(row.file_id.to_string()),
                data_source_id: row.data_source_id.to_string(),
                partition_index: row.partition_index,
                path: row.path.to_string(),
                size: row.size,
                catalog_confirms_empty: row.catalog_confirms_empty,
                encrypted: row.encrypted,
                content_identity: row.content_identity.to_string(),
                companions: Vec::new(),
                evidence_kind,
                parser,
                category: definition.category.to_string(),
                modified_at: row.modified_at,
            });
    }
    Ok(())
}

fn candidate_kind_and_parser(
    definition: &EvidenceCategoryDef,
    normalized: &str,
) -> (String, String) {
    if definition.category == "Email" {
        email_kind_and_parser(normalized)
    } else {
        (
            definition.evidence_kind.to_string(),
            definition.parser.to_string(),
        )
    }
}

fn email_kind_and_parser(normalized: &str) -> (String, String) {
    if normalized.ends_with(".eml") || normalized.ends_with(".emlx") {
        return ("email_eml_emlx".to_string(), "email.eml_emlx".to_string());
    }
    if normalized.ends_with(".mbox") {
        return ("email_mbox".to_string(), "email.mbox".to_string());
    }
    if normalized.ends_with(".box") {
        return (
            "email_foxmail_box".to_string(),
            "email.foxmail_box".to_string(),
        );
    }
    if normalized.ends_with("/mails/index") {
        return (
            "email_foxmail_index".to_string(),
            "email.foxmail_index".to_string(),
        );
    }
    if normalized.ends_with("/accounts/account.rec0") {
        return (
            "email_foxmail_account".to_string(),
            "email.foxmail_account".to_string(),
        );
    }
    if normalized.ends_with(".pst") {
        return ("email_pst".to_string(), "email.pst".to_string());
    }
    if normalized.ends_with(".ost") {
        return ("email_ost".to_string(), "email.ost".to_string());
    }
    ("email".to_string(), "email".to_string())
}

pub fn evidence_candidates_for_categories(
    conn: &(impl SourceReadAccess + ?Sized),
    categories: &[&str],
) -> Result<Vec<EvidenceCandidate>, AnalysisServiceError> {
    let cancel_token = AtomicBool::new(false);
    evidence_candidates_for_categories_with_cancel(conn, categories, &cancel_token)
}

pub(crate) fn evidence_candidates_for_categories_with_cancel(
    conn: &(impl SourceReadAccess + ?Sized),
    categories: &[&str],
    cancel_token: &AtomicBool,
) -> Result<Vec<EvidenceCandidate>, AnalysisServiceError> {
    evidence_candidates_for_categories_with_preparation(conn, categories, cancel_token, |_| {})
        .map(|(candidates, _, _)| candidates)
}

fn evidence_candidates_for_categories_with_preparation(
    conn: &(impl SourceReadAccess + ?Sized),
    categories: &[&str],
    cancel_token: &AtomicBool,
    progress: impl FnMut(u64),
) -> Result<
    (
        Vec<EvidenceCandidate>,
        Option<LinuxKernelCatalog>,
        PreparationCatalog,
    ),
    AnalysisServiceError,
> {
    evidence_candidates_for_categories_with_preparation_and_probe(
        conn,
        categories,
        cancel_token,
        &mut |_| Ok(None),
        progress,
    )
}

pub(crate) fn evidence_candidates_for_categories_with_preparation_and_probe(
    conn: &(impl SourceReadAccess + ?Sized),
    categories: &[&str],
    cancel_token: &AtomicBool,
    probe: &mut dyn FnMut(&FileEntryRecord) -> Result<Option<&'static str>, String>,
    mut progress: impl FnMut(u64),
) -> Result<
    (
        Vec<EvidenceCandidate>,
        Option<LinuxKernelCatalog>,
        PreparationCatalog,
    ),
    AnalysisServiceError,
> {
    ensure_supported_analysis_categories(categories)?;
    ensure_not_cancelled(cancel_token)?;
    let definitions = selected_evidence_category_defs(categories);
    if definitions.is_empty() {
        return Ok((Vec::new(), None, PreparationCatalog::default()));
    }
    let discovery = discover_evidence_candidates_with_definitions(
        conn,
        &definitions,
        cancel_token,
        probe,
        &mut progress,
    )?;
    ensure_not_cancelled(cancel_token)?;
    let candidates = categories
        .iter()
        .filter_map(|category| discovery.candidates.get(*category))
        .flatten()
        .cloned()
        .collect();
    Ok((
        candidates,
        discovery.linux_kernel_catalog,
        discovery.preparation,
    ))
}

fn selected_evidence_category_defs(categories: &[&str]) -> Vec<EvidenceCategoryDef> {
    evidence_category_defs()
        .iter()
        .filter(|definition| categories.contains(&definition.category))
        .copied()
        .collect()
}

#[cfg(test)]
#[path = "../../../tests/unit/analysis_service/candidates/common.rs"]
mod tests;
