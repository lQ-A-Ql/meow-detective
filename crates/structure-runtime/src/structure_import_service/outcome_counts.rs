use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use crate::structure_runtime::{
    native_catalog::PublishedCatalogResult, ActivityDefinition, RuntimeError,
};
use domain::structure::{
    ActivityState, RunOwner, SourceCaptureRef, SourceRevisionRef, StructureBootstrapResult,
    StructureInputRef, StructureSubmission, TargetFailure,
};
use import_core::{
    import_analysis::JobOutcomeCounts,
    native_catalog_service::CatalogBuildResult,
    native_processing_service::{NativeProcessingKind, NativeProcessingResult},
};
use persistence_source::analysis_results::{
    read_analysis_result_with_scope, AnalysisResultRef, AnalysisResultScope,
};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo,
    source_meta_repo::SourceMetaRepo,
    source_revision_repo::SourceRevisionRepo,
    storage_control_repo::{StorageControlRepo, StorageOperationState},
    structure_receipt_repo::{StoredStructureReceipt, StructureReceiptRepo},
    structure_run_control_repo::StructureRunControlRepo,
    structure_run_input_repo::StructureRunInputRepo,
    structure_run_repo::{RunActivity, RunPageRequest, StructureRunRepo},
};
use serde::{Deserialize, Serialize};

use super::StructureImportError;
use crate::structure_run_service::StructureRunServiceError;

type Result<T> = std::result::Result<T, StructureImportError>;
const CATALOG_RESULT_KEY: &str = "native-catalog:publication-result:v1";

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SourceOutcome {
    pub capture: Option<SourceCaptureRef>,
    pub failure: Option<TargetFailure>,
    pub published: Option<CatalogBuildResult>,
    pub catalog_unavailability: Option<TargetFailure>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OutcomeReport {
    pub counts: JobOutcomeCounts,
    pub sources: BTreeMap<String, SourceOutcome>,
    catalog_identities: BTreeSet<(String, String, String)>,
    receipts: BTreeSet<String>,
}

impl OutcomeReport {
    pub(crate) fn terminal(submission: &StructureSubmission) -> Self {
        let mut sources = BTreeMap::new();
        for input in &submission.inputs {
            let source = match input {
                StructureInputRef::Registered { capture } => SourceOutcome {
                    capture: Some(capture.clone()),
                    ..Default::default()
                },
                StructureInputRef::Intake { .. } => SourceOutcome::default(),
            };
            sources.insert(input.source_id().into(), source);
        }
        Self {
            counts: JobOutcomeCounts::default(),
            sources,
            catalog_identities: BTreeSet::new(),
            receipts: BTreeSet::new(),
        }
    }
}

pub(crate) fn collect(
    connection: &rusqlite::Connection,
    case_root: &Path,
    owner: &RunOwner,
    submission: &StructureSubmission,
) -> Result<OutcomeReport> {
    let selected = StructureRunControlRepo::new(connection)
        .required_input_source_ids(owner)
        .map_err(|error| error.into_run_error())?;
    let mut report = OutcomeReport {
        counts: JobOutcomeCounts::default(),
        sources: BTreeMap::new(),
        catalog_identities: BTreeSet::new(),
        receipts: BTreeSet::new(),
    };
    for input in submission
        .inputs
        .iter()
        .filter(|input| selected.contains(input.source_id()))
    {
        let source = match input {
            StructureInputRef::Registered { capture } => SourceOutcome {
                capture: Some(capture.clone()),
                ..Default::default()
            },
            StructureInputRef::Intake { intake } => {
                let stored = StructureRunInputRepo::new(connection)
                    .find(owner, &intake.ticket_id)
                    .map_err(StructureRunServiceError::from)?;
                let mut source = SourceOutcome::default();
                if let Some(stored) = stored {
                    match stored.result {
                        StructureBootstrapResult::Frozen { receipt } => {
                            source.capture = Some(receipt.capture)
                        }
                        StructureBootstrapResult::Observed { receipt } => {
                            source.capture = Some(receipt.capture)
                        }
                        StructureBootstrapResult::Failed { failure, .. } => {
                            if !matches!(failure, TargetFailure::Cancelled { .. }) {
                                add(&mut report.counts, 0, 0, 1)?;
                            }
                            source.failure = Some(failure);
                        }
                    }
                }
                source
            }
        };
        report.sources.insert(input.source_id().into(), source);
    }
    let runs = StructureRunRepo::new(connection);
    let mut cursor = None;
    loop {
        let page = runs.list_activities(
            &owner.key,
            &owner.attempt_id,
            RunPageRequest {
                limit: 128,
                max_bytes: 4 * 1024 * 1024,
                cursor,
            },
        )?;
        for activity in page.entries {
            report.activity(connection, case_root, owner, activity)?;
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    let ids = report.sources.keys().cloned().collect::<Vec<_>>();
    for id in ids {
        if submission.import_options.is_none() {
            break;
        }
        let source = &report.sources[&id];
        let Some(capture) = &source.capture else {
            continue;
        };
        if let Some(result) = published_catalog(connection, case_root, capture)? {
            report.catalog(result.clone())?;
            report.sources.get_mut(&id).unwrap().published = Some(result);
        }
    }
    Ok(report)
}

impl OutcomeReport {
    fn activity(
        &mut self,
        connection: &rusqlite::Connection,
        case_root: &Path,
        owner: &RunOwner,
        row: RunActivity,
    ) -> Result<()> {
        if row
            .registration
            .definition
            .get("kind")
            .and_then(serde_json::Value::as_str)
            == Some("source_bootstrap")
        {
            return Ok(());
        }
        let definition: ActivityDefinition =
            serde_json::from_value(row.registration.definition.clone())
                .map_err(StructureRunServiceError::from)?;
        let activity = &row.registration.activity;
        if matches!(
            activity.state,
            ActivityState::Failed | ActivityState::Blocked | ActivityState::Cancelled
        ) {
            let failure = activity
                .failure
                .as_ref()
                .ok_or(StructureImportError::InputSettings)?;
            self.failure(&definition, failure, false)?;
            return Ok(());
        }
        if activity.state != ActivityState::Succeeded {
            return Ok(());
        }
        if let Some(failure) = StructureRunRepo::new(connection).activity_unavailability(
            &owner.key,
            &owner.attempt_id,
            &activity.work_key,
        )? {
            self.failure(&definition, &failure, true)?;
        }
        if !matches!(
            definition.work.adapter_id.as_str(),
            "native-catalog" | "native-processing"
        ) {
            return Ok(());
        }
        self.saved_output(connection, case_root, owner, &definition, row)
    }

    fn failure(
        &mut self,
        definition: &ActivityDefinition,
        failure: &TargetFailure,
        unavailable: bool,
    ) -> Result<()> {
        if !matches!(
            failure,
            TargetFailure::RequiredDependencyFailed | TargetFailure::Cancelled { .. }
        ) {
            add(&mut self.counts, 0, 0, 1)?;
        }
        if let Some(capture) = definition.subject.source() {
            if let Some(source) = self.sources.get_mut(&capture.source.source_id) {
                if unavailable && definition.work.adapter_id == "native-catalog" {
                    source.catalog_unavailability = Some(failure.clone());
                }
                if source.failure.is_none()
                    || source.failure == Some(TargetFailure::RequiredDependencyFailed)
                {
                    source.failure = Some(failure.clone());
                }
            }
        }
        Ok(())
    }

    fn saved_output(
        &mut self,
        connection: &rusqlite::Connection,
        case_root: &Path,
        owner: &RunOwner,
        definition: &ActivityDefinition,
        row: RunActivity,
    ) -> Result<()> {
        let activity = row.registration.activity;
        let output_receipt = activity
            .output_receipt
            .as_deref()
            .ok_or(StructureImportError::InputSettings)?;
        let checkpoint = StructureRunRepo::new(connection)
            .get_checkpoint(
                &owner.key,
                &owner.attempt_id,
                &activity.work_key,
                output_receipt,
            )?
            .ok_or(StructureImportError::InputSettings)?;
        let stored: StoredOutputMetadata =
            serde_json::from_value(checkpoint.payload).map_err(StructureRunServiceError::from)?;
        match definition.work.adapter_id.as_str() {
            "native-catalog"
                if matches!(
                    stored.native_kind.as_deref(),
                    Some("catalog" | "published_catalog")
                ) && stored.analysis_profile.is_none() => {}
            "native-processing"
                if stored.native_kind.is_none()
                    && stored.analysis_profile.as_deref() == Some("native-processing") => {}
            _ => return Err(StructureImportError::InputSettings),
        }
        let receipt = StructureReceiptRepo::new(connection)
            .get_for_run(owner, &checkpoint.checkpoint_id)
            .map_err(StructureRunServiceError::from)?
            .ok_or(StructureImportError::InputSettings)?;
        let StoredStructureReceipt::Snapshot(receipt) = receipt else {
            return Err(StructureImportError::InputSettings);
        };
        let body = read_analysis_result_with_scope(
            case_root,
            &receipt.source_revision,
            &receipt.id,
            stored.scope,
        )
        .map_err(RuntimeError::from)
        .map_err(StructureRunServiceError::from)?;
        if body.reference != stored.reference || body.receipt != receipt {
            return Err(StructureImportError::InputSettings);
        }
        if !self.receipts.insert(receipt.id.clone()) {
            return Ok(());
        }
        match stored.native_kind.as_deref() {
            Some("catalog") => {
                let catalog: CatalogBuildResult =
                    serde_json::from_value(body.output).map_err(StructureRunServiceError::from)?;
                if catalog.capture.source != receipt.source_revision {
                    return Err(StructureImportError::InputSettings);
                }
                self.catalog(catalog)
            }
            Some("published_catalog") => {
                let catalog: PublishedCatalogResult =
                    serde_json::from_value(body.output).map_err(StructureRunServiceError::from)?;
                if catalog.capture.source != receipt.source_revision {
                    return Err(StructureImportError::InputSettings);
                }
                Ok(())
            }
            None => {
                let processing: NativeProcessingResult =
                    serde_json::from_value(body.output).map_err(StructureRunServiceError::from)?;
                self.processing(definition, &receipt.source_revision, processing)
            }
            _ => Err(StructureImportError::InputSettings),
        }
    }

    fn catalog(&mut self, catalog: CatalogBuildResult) -> Result<()> {
        let identity = (
            catalog.capture.source.source_id.clone(),
            catalog.publication.generation.clone(),
            catalog.publication.batch_receipt.clone(),
        );
        if self.catalog_identities.insert(identity) {
            add(
                &mut self.counts,
                u64::from(catalog.counts.warnings),
                u64::from(catalog.counts.skipped),
                u64::from(catalog.counts.failed),
            )?;
        }
        if let Some(source) = self.sources.get(&catalog.capture.source.source_id) {
            if source.capture.as_ref() != Some(&catalog.capture) {
                return Err(StructureImportError::InputSettings);
            }
        }
        Ok(())
    }

    fn processing(
        &mut self,
        definition: &ActivityDefinition,
        source: &SourceRevisionRef,
        processing: NativeProcessingResult,
    ) -> Result<()> {
        if processing.source_revision != *source
            || definition.work.operation_id != format!("process-{}", processing.kind.as_str())
            || definition.work.adapter_id != "native-processing"
        {
            return Err(StructureImportError::InputSettings);
        }
        let mut skipped = processing.counts.skipped_inputs;
        match processing.kind {
            NativeProcessingKind::Artifacts | NativeProcessingKind::Email => {
                let details: transport::dto::AnalysisExtractionRunDto =
                    serde_json::from_value(processing.details)
                        .map_err(StructureRunServiceError::from)?;
                skipped = sum(skipped, details.diagnostic_counts.capability_limits)?;
                skipped = sum(skipped, details.diagnostic_counts.empty_inputs)?;
            }
            NativeProcessingKind::Search => {
                let details: SearchMetadata = serde_json::from_value(processing.details)
                    .map_err(StructureRunServiceError::from)?;
                if let Some(content) = details.content {
                    skipped = sum(skipped, content.skipped_count)?;
                }
            }
            NativeProcessingKind::Graph
            | NativeProcessingKind::Platform
            | NativeProcessingKind::Timeline
            | NativeProcessingKind::Android => {}
        }
        add(
            &mut self.counts,
            processing.diagnostics.len() as u64,
            skipped,
            processing.counts.failed_inputs,
        )
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredOutputMetadata {
    reference: AnalysisResultRef,
    native_kind: Option<String>,
    analysis_profile: Option<String>,
    scope: AnalysisResultScope,
}

#[derive(Deserialize)]
struct SearchMetadata {
    content: Option<SearchContent>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchContent {
    skipped_count: u64,
}

fn published_catalog(
    connection: &rusqlite::Connection,
    case_root: &Path,
    capture: &SourceCaptureRef,
) -> Result<Option<CatalogBuildResult>> {
    let id = domain::DataSourceId(capture.source.source_id.clone());
    let sources = DataSourceRepo::new(connection);
    let Some(storage) = sources.find_storage(&id)? else {
        return Ok(None);
    };
    if !matches!(storage.import_state.as_str(), "ready" | "ready_metadata") {
        return Ok(None);
    }
    SourceRevisionRepo::new(connection).require_current(&capture.source)?;
    let control =
        source_kernel::source_db::open_registered_source_db_read_only(connection, case_root, &id)?;
    let stored = SourceMetaRepo::new(&control)
        .read(CATALOG_RESULT_KEY)?
        .ok_or(StructureImportError::InputSettings)?;
    let result: CatalogBuildResult =
        serde_json::from_str(&stored).map_err(StructureRunServiceError::from)?;
    let publication = StorageControlRepo::new(connection)
        .find_operation(&result.publication.operation_id)?
        .ok_or(StructureImportError::InputSettings)?;
    if result.capture != *capture
        || publication.state != StorageOperationState::Published
        || publication.case_id != capture.source.case_id
        || publication.source_id.as_deref() != Some(id.0.as_str())
        || publication.attempt_id != result.publication.attempt_id
        || publication.expected_batch_digest.as_deref()
            != Some(result.publication.batch_receipt.as_str())
        || result.publication.manifest.source_id != id.0
        || result.publication.manifest.attempt_id != result.publication.attempt_id
        || result.publication.manifest.projection_batch_digest != result.publication.batch_receipt
    {
        return Err(StructureImportError::InputSettings);
    }
    Ok(Some(result))
}

fn add(counts: &mut JobOutcomeCounts, warnings: u64, skipped: u64, failed: u64) -> Result<()> {
    let count = |current: u32, increment: u64| -> Result<u32> {
        current
            .checked_add(u32::try_from(increment).map_err(|_| overflow())?)
            .ok_or_else(overflow)
    };
    counts.warning_count = count(counts.warning_count, warnings)?;
    counts.skipped_count = count(counts.skipped_count, skipped)?;
    counts.failed_count = count(counts.failed_count, failed)?;
    Ok(())
}

fn sum(left: u64, right: u64) -> Result<u64> {
    left.checked_add(right).ok_or_else(overflow)
}

fn overflow() -> StructureImportError {
    StructureRunServiceError::Runtime(RuntimeError::Capacity).into()
}
