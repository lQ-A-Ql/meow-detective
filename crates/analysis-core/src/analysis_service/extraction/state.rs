use super::{ExtractionOutcome, PluginExtractFailure};
use crate::analysis_service::candidates::{EvidenceCandidate, LinuxCatalogMetadata};
use crate::analysis_service::capability::{
    checkpoint_versions, find_capability, AnalysisCapability,
};
use crate::analysis_service::error::AnalysisServiceError;
use domain::analysis_query::{
    AnalysisExtractionRunDto, AnalysisExtractionSectionRunDto, AnalysisParseStatusDto,
};
use persistence_source::repositories::AnalysisScanRepo;
use persistence_source::repositories::ArtifactRepo;
use persistence_source::repositories::CleanAnalysisCandidateScan;
use persistence_source::repositories::CompleteAnalysisCandidateScan;
use persistence_source::repositories::DiagnosticAnalysisCandidateScan;
use persistence_source::repositories::TimelineRepo;
use std::collections::{BTreeMap, HashMap, HashSet};

pub(super) type AnalysisCheckpointKey = (String, String, u64, String);
pub(super) type CleanScanKeys = HashSet<AnalysisCheckpointKey>;
pub(super) type DiagnosticScanKeys =
    HashMap<AnalysisCheckpointKey, DiagnosticAnalysisCandidateScan>;

pub(super) struct PersistedExtractionOutcome {
    pub(super) artifact_count: u64,
    pub(super) timeline_event_count: u64,
    pub(super) warnings: Vec<String>,
    pub(super) output_digest: String,
    pub(super) diagnostic_counts: domain::analysis_query::AnalysisDiagnosticCountsDto,
}

#[derive(Debug, Clone)]
struct SectionProgress {
    key: String,
    label: String,
    scanned_count: u64,
    artifact_count: u64,
    timeline_event_count: u64,
    warnings: Vec<String>,
    retryable_failure_count: u64,
}

impl SectionProgress {
    fn new(capability: AnalysisCapability) -> Self {
        Self {
            key: capability.key.to_string(),
            label: capability.section_label.to_string(),
            scanned_count: 0,
            artifact_count: 0,
            timeline_event_count: 0,
            warnings: Vec::new(),
            retryable_failure_count: 0,
        }
    }

    fn record_scan(&mut self, outcome: &ExtractionOutcome) {
        self.scanned_count += 1;
        self.artifact_count += outcome.artifacts.len() as u64;
        self.timeline_event_count += outcome.timeline_events.len() as u64;
        self.warnings.extend(outcome.warnings.iter().cloned());
    }

    fn record_checkpoint(
        &mut self,
        artifact_count: u64,
        timeline_event_count: u64,
        warnings: &[String],
    ) {
        self.scanned_count += 1;
        self.artifact_count += artifact_count;
        self.timeline_event_count += timeline_event_count;
        self.warnings.extend(warnings.iter().cloned());
    }

    fn into_dto(self) -> AnalysisExtractionSectionRunDto {
        AnalysisExtractionSectionRunDto {
            key: self.key,
            label: self.label,
            status: extraction_status(
                self.scanned_count,
                &self.warnings,
                self.retryable_failure_count,
            ),
            scanned_count: self.scanned_count,
            artifact_count: self.artifact_count,
            timeline_event_count: self.timeline_event_count,
            warnings: self.warnings,
        }
    }
}

/// How a replaced output set is addressed: built-in capabilities replace by
/// `extractor_id` prefix (`registry.`, `browser.`, ...); plugin outputs carry
/// the bare plugin id (M2 provenance contract) and are replaced by exact id.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum AnalysisOutputProducer {
    Prefix(&'static str),
    ExtractorId(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct AnalysisOutputReplacement {
    pub(crate) source_object_id: String,
    pub(crate) producer: AnalysisOutputProducer,
}

pub(super) struct ExtractionState {
    pub(super) warnings: Vec<String>,
    pub(super) scanned_count: u64,
    pub(super) timeline_event_count: u64,
    sections: BTreeMap<String, SectionProgress>,
    pub(super) clean_scans: Vec<CleanAnalysisCandidateScan>,
    pub(super) diagnostic_scans: Vec<DiagnosticAnalysisCandidateScan>,
    pub(super) complete_scans: Vec<CompleteAnalysisCandidateScan>,
    pub(super) linux_catalog: Option<LinuxCatalogMetadata>,
    pub(super) checkpoint_hit_count: u64,
    pub(super) retryable_failure_count: u64,
    plugin_failures: Vec<PluginExtractFailure>,
    diagnostic_counts: domain::analysis_query::AnalysisDiagnosticCountsDto,
}

impl ExtractionState {
    pub(super) fn new(selected: &[AnalysisCapability]) -> Self {
        Self {
            warnings: Vec::new(),
            scanned_count: 0,
            timeline_event_count: 0,
            sections: selected
                .iter()
                .map(|capability| {
                    (
                        capability.key.to_string(),
                        SectionProgress::new(*capability),
                    )
                })
                .collect(),
            clean_scans: Vec::new(),
            diagnostic_scans: Vec::new(),
            complete_scans: Vec::new(),
            linux_catalog: None,
            checkpoint_hit_count: 0,
            retryable_failure_count: 0,
            plugin_failures: Vec::new(),
            diagnostic_counts: Default::default(),
        }
    }

    pub(super) fn record_linux_catalog(&mut self, catalog: LinuxCatalogMetadata) {
        self.linux_catalog = Some(catalog);
    }

    pub(super) fn record_persisted_outcome(
        &mut self,
        capability: AnalysisCapability,
        candidate: &EvidenceCandidate,
        outcome: PersistedExtractionOutcome,
    ) {
        if outcome.artifact_count > 0 || outcome.timeline_event_count > 0 {
            self.complete_scans.push(CompleteAnalysisCandidateScan {
                source_object_id: candidate.file_id.0.clone(),
                capability_key: capability.key.to_string(),
                extractor_version: capability.extractor_version().to_string(),
                source_size: candidate.size,
                content_identity: candidate.content_identity.clone(),
                artifact_count: outcome.artifact_count,
                timeline_event_count: outcome.timeline_event_count,
                output_digest: outcome.output_digest.clone(),
                warnings: outcome.warnings.clone(),
                diagnostic_counts: outcome.diagnostic_counts.into_checkpoint(),
            });
        } else if outcome.warnings.is_empty() {
            self.clean_scans.push(CleanAnalysisCandidateScan {
                source_object_id: candidate.file_id.0.clone(),
                capability_key: capability.key.to_string(),
                extractor_version: capability.extractor_version().to_string(),
                source_size: candidate.size,
                content_identity: candidate.content_identity.clone(),
            });
        } else {
            self.diagnostic_scans.push(DiagnosticAnalysisCandidateScan {
                source_object_id: candidate.file_id.0.clone(),
                capability_key: capability.key.to_string(),
                extractor_version: capability.extractor_version().to_string(),
                source_size: candidate.size,
                content_identity: candidate.content_identity.clone(),
                warnings: outcome.warnings.clone(),
                diagnostic_counts: outcome.diagnostic_counts.into_checkpoint(),
            });
        }
        self.record_persisted_observation(capability, &outcome);
    }

    /// Plugin candidates never participate in scan checkpoints: their outputs
    /// carry per-plugin ids/versions that the shared version/digest
    /// validation cannot address. Re-extraction stays idempotent through
    /// exact-id output replacements, one per plugin that ran on the candidate.
    pub(super) fn record_persisted_plugin_outcome(
        &mut self,
        capability: AnalysisCapability,
        outcome: PersistedExtractionOutcome,
        failures: Vec<PluginExtractFailure>,
    ) {
        self.sections
            .entry(capability.key.to_string())
            .or_insert_with(|| SectionProgress::new(capability))
            .retryable_failure_count += failures.len() as u64;
        self.retryable_failure_count = self
            .retryable_failure_count
            .saturating_add(failures.len() as u64);
        self.plugin_failures.extend(failures);
        self.record_persisted_observation(capability, &outcome);
    }

    pub(super) fn take_plugin_failures(&mut self) -> Vec<PluginExtractFailure> {
        std::mem::take(&mut self.plugin_failures)
    }

    pub(super) fn replay_diagnostic(
        &mut self,
        capability: AnalysisCapability,
        scan: &DiagnosticAnalysisCandidateScan,
    ) {
        self.checkpoint_hit_count += 1;
        self.record_observation(
            capability,
            ExtractionOutcome {
                warnings: scan.warnings.clone(),
                diagnostic_counts: scan.diagnostic_counts.into(),
                ..ExtractionOutcome::default()
            },
        );
    }

    pub(super) fn replay_clean(&mut self, capability: AnalysisCapability) {
        self.checkpoint_hit_count += 1;
        self.diagnostic_counts.empty_inputs += 1;
        self.record_observation(capability, ExtractionOutcome::default());
    }

    pub(super) fn replay_complete(
        &mut self,
        capability: AnalysisCapability,
        scan: &CompleteAnalysisCandidateScan,
    ) {
        self.checkpoint_hit_count += 1;
        self.scanned_count += 1;
        self.timeline_event_count = self
            .timeline_event_count
            .saturating_add(scan.timeline_event_count);
        self.sections
            .entry(capability.key.to_string())
            .or_insert_with(|| SectionProgress::new(capability))
            .record_checkpoint(
                scan.artifact_count,
                scan.timeline_event_count,
                &scan.warnings,
            );
        self.warnings.extend(scan.warnings.iter().cloned());
        self.diagnostic_counts.merge(scan.diagnostic_counts.into());
    }

    pub(super) fn record_warning(&mut self, capability: AnalysisCapability, warning: String) {
        self.record_retryable_failure(capability, warning);
    }

    pub(super) fn record_retained_failure(
        &mut self,
        capability: AnalysisCapability,
        observation: PersistedExtractionOutcome,
    ) {
        self.sections
            .entry(capability.key.to_string())
            .or_insert_with(|| SectionProgress::new(capability))
            .retryable_failure_count += observation.diagnostic_counts.read_failures;
        self.retryable_failure_count += observation.diagnostic_counts.read_failures;
        self.record_persisted_observation(capability, &observation);
    }

    /// Warning surfaced in the run DTO and section progress that does not
    /// count as a retryable failure (e.g. timezone fallback to UTC).
    pub(super) fn record_informational_warning(
        &mut self,
        capability: AnalysisCapability,
        warning: String,
    ) {
        self.diagnostic_counts.capability_limits += 1;
        self.sections
            .entry(capability.key.to_string())
            .or_insert_with(|| SectionProgress::new(capability))
            .warnings
            .push(warning.clone());
        self.warnings.push(warning);
    }

    pub(super) fn record_retryable_failure(
        &mut self,
        capability: AnalysisCapability,
        warning: String,
    ) {
        tracing::error!(
            category = capability.key,
            reason = %warning,
            "Artifact candidate extraction failed: {warning}"
        );
        self.diagnostic_counts.read_failures += 1;
        self.retryable_failure_count += 1;
        let section = self
            .sections
            .entry(capability.key.to_string())
            .or_insert_with(|| SectionProgress::new(capability));
        section.retryable_failure_count += 1;
        section.warnings.push(warning.clone());
        self.warnings.push(warning);
    }

    pub(super) fn record_candidate_failure(
        &mut self,
        capability: AnalysisCapability,
        candidate: &EvidenceCandidate,
        warning: String,
    ) {
        self.diagnostic_scans.push(DiagnosticAnalysisCandidateScan {
            source_object_id: candidate.file_id.0.clone(),
            capability_key: capability.key.to_owned(),
            extractor_version: capability.extractor_version().to_owned(),
            source_size: candidate.size,
            content_identity: candidate.content_identity.clone(),
            warnings: vec![warning.clone()],
            diagnostic_counts: [0, 0, 1, 0, 0],
        });
        self.record_retryable_failure(capability, warning);
    }

    pub(super) fn into_dto(
        self,
        artifact_count: u64,
        generated_at: String,
    ) -> AnalysisExtractionRunDto {
        let status = extraction_status(
            self.scanned_count,
            &self.warnings,
            self.retryable_failure_count,
        );
        AnalysisExtractionRunDto {
            status,
            scanned_count: self.scanned_count,
            checkpoint_hit_count: self.checkpoint_hit_count,
            artifact_count,
            timeline_event_count: self.timeline_event_count,
            sections: self
                .sections
                .into_values()
                .map(SectionProgress::into_dto)
                .collect(),
            generated_at,
            warnings: self.warnings,
            diagnostic_counts: self.diagnostic_counts,
        }
    }

    fn record_observation(&mut self, capability: AnalysisCapability, outcome: ExtractionOutcome) {
        self.diagnostic_counts.merge(outcome.diagnostic_counts);
        self.scanned_count += 1;
        self.timeline_event_count += outcome.timeline_events.len() as u64;
        self.sections
            .entry(capability.key.to_string())
            .or_insert_with(|| SectionProgress::new(capability))
            .record_scan(&outcome);
        self.warnings.extend(outcome.warnings.iter().cloned());
    }

    fn record_persisted_observation(
        &mut self,
        capability: AnalysisCapability,
        outcome: &PersistedExtractionOutcome,
    ) {
        self.diagnostic_counts.merge(outcome.diagnostic_counts);
        self.scanned_count = self.scanned_count.saturating_add(1);
        self.timeline_event_count = self
            .timeline_event_count
            .saturating_add(outcome.timeline_event_count);
        self.sections
            .entry(capability.key.to_string())
            .or_insert_with(|| SectionProgress::new(capability))
            .record_checkpoint(
                outcome.artifact_count,
                outcome.timeline_event_count,
                &outcome.warnings,
            );
        self.warnings.extend(outcome.warnings.iter().cloned());
    }
}

pub(super) fn existing_clean_scan_keys(
    conn: &(impl persistence_source::SourceReadAccess + ?Sized),
) -> Result<CleanScanKeys, AnalysisServiceError> {
    let mut valid = HashSet::new();
    let mut scans = Vec::new();
    for version in checkpoint_versions() {
        scans.extend(AnalysisScanRepo::new(conn).list_clean_for_version(version)?);
    }
    for scan in scans {
        if !find_capability(&scan.capability_key)
            .is_some_and(|capability| capability.extractor_version() == scan.extractor_version)
        {
            continue;
        }
        if scan_has_no_outputs(conn, &scan.source_object_id, &scan.capability_key)? {
            valid.insert((
                scan.source_object_id,
                scan.capability_key,
                scan.source_size,
                scan.content_identity,
            ));
        }
    }
    Ok(valid)
}

pub(super) fn existing_diagnostic_scan_keys(
    conn: &(impl persistence_source::SourceReadAccess + ?Sized),
) -> Result<DiagnosticScanKeys, AnalysisServiceError> {
    let mut valid = HashMap::new();
    let mut scans = Vec::new();
    for version in checkpoint_versions() {
        scans.extend(AnalysisScanRepo::new(conn).list_diagnostics_for_version(version)?);
    }
    for scan in scans {
        if scan.diagnostic_counts[2] > 0
            || !find_capability(&scan.capability_key)
                .is_some_and(|capability| capability.extractor_version() == scan.extractor_version)
        {
            continue;
        }
        if scan_has_no_outputs(conn, &scan.source_object_id, &scan.capability_key)? {
            valid.insert(
                (
                    scan.source_object_id.clone(),
                    scan.capability_key.clone(),
                    scan.source_size,
                    scan.content_identity.clone(),
                ),
                scan,
            );
        }
    }
    Ok(valid)
}

fn scan_has_no_outputs(
    conn: &(impl persistence_source::SourceReadAccess + ?Sized),
    source_object_id: &str,
    capability_key: &str,
) -> Result<bool, AnalysisServiceError> {
    let Some(capability) = crate::analysis_service::capability::find_capability(capability_key)
    else {
        return Ok(false);
    };
    let prefix = capability.producer_prefix();
    Ok(
        ArtifactRepo::new(conn).count_analysis_outputs(source_object_id, prefix)? == 0
            && TimelineRepo::new(conn).count_analysis_outputs(source_object_id, prefix)? == 0,
    )
}

fn extraction_status(
    scanned_count: u64,
    warnings: &[String],
    retryable_failure_count: u64,
) -> AnalysisParseStatusDto {
    match (scanned_count, warnings.is_empty(), retryable_failure_count) {
        (0, _, 0) => AnalysisParseStatusDto::NotFound,
        (0, _, _) => AnalysisParseStatusDto::Failed,
        (_, true, 0) => AnalysisParseStatusDto::Parsed,
        _ => AnalysisParseStatusDto::Partial,
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/analysis_service/extraction/state.rs"]
mod tests;
