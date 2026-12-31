use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, Arc, RwLockWriteGuard},
};

use domain::structure::SourceBinding;
use persistence_source::{
    analysis_results::{read_analysis_result, AnalysisResult, AnalysisResultRef},
    runtime::ReadOnlySourceStorageHandle,
    store::{SourceGenerationManifest, SourceReadHandle, SourceReadSnapshot, StorageError},
};
use persistence_sqlite::repositories::SourceCapabilityRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StructureReceiptRepo;
use persistence_sqlite::CaseReadAccess;

use crate::analysis_service::{AnalysisInput, AnalysisServiceError};

#[derive(serde::Deserialize)]
struct BaselineOutput {
    manifest: BaselineManifest,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct BaselineManifest {
    generation: String,
    catalog: SourceGenerationManifest,
    covered_categories: BTreeSet<String>,
}

pub struct AnalysisBaseline {
    store: Arc<SourceReadHandle>,
    snapshot: Arc<SourceReadSnapshot>,
    sequence: u64,
    _handle: ReadOnlySourceStorageHandle,
    binding: SourceBinding,
    scope: source_kernel::source_runtime::SourceReadScope,
    case_root: PathBuf,
    reference: Option<(AnalysisResultRef, String)>,
    categories: BTreeSet<String>,
}

impl AnalysisBaseline {
    pub fn resolve(
        connection: &(impl CaseReadAccess + ?Sized),
        root: &Path,
        scope: &source_kernel::source_runtime::SourceReadScope,
        cancel: &AtomicBool,
    ) -> Result<Self, AnalysisServiceError> {
        crate::analysis_service::ensure_not_cancelled(cancel)?;
        scope.validate_cached()?;
        let case_root = verified_case_root(connection, root)?;
        let binding = source_kernel::source_runtime::binding_for_scope(scope);
        let capture = binding.capture();
        let revisions = SourceRevisionRepo::new(connection);
        revisions.require_current(&capture.source)?;
        let content = revisions.find_revision(&capture.source)?.ok_or_else(|| {
            AnalysisServiceError::InvalidInput("analysis capture is missing".into())
        })?;
        if content.acquisition_id != capture.acquisition_id {
            return Err(AnalysisServiceError::InvalidInput(
                "analysis acquisition changed".into(),
            ));
        }
        let selected = confirmed_baseline(connection, root, &binding)?;
        let control = persistence_source::control::open_registered_source_db_read_only(
            connection,
            root,
            &domain::DataSourceId(capture.source.source_id.clone()),
        )?;
        let current_generation = persistence_source::control::generation_name(&control)?;
        let handle = persistence_source::runtime::open_source_generation_read_only(
            root,
            &capture.source.source_id,
            &current_generation,
        )
        .map_err(|error| AnalysisServiceError::Other(error.to_string()))?;
        let manifest = handle
            .generation_manifest(&capture.source.source_id)
            .map_err(|error| AnalysisServiceError::Other(error.to_string()))?;
        if selected.as_ref().is_some_and(|(confirmed, _)| {
            confirmed.catalog.immutable_data_digest != manifest.immutable_data_digest
        }) {
            return Err(AnalysisServiceError::InvalidInput(
                "analysis baseline manifest changed".into(),
            ));
        }
        let expected_identity =
            serde_json::json!({"immutable": manifest.immutable_data_digest}).to_string();
        if expected_identity != scope.generation_identity() {
            return Err(AnalysisServiceError::InvalidInput(
                "analysis baseline catalog changed".into(),
            ));
        }
        // For same-generation reuse, retain the snapshot and update sequence
        // whose record sets were verified.
        let current_result = match selected.as_ref() {
            Some((confirmed, result)) if confirmed.generation == current_generation => Some(result),
            Some((confirmed, result)) => {
                verify_confirmed_generation(
                    root,
                    &capture.source.source_id,
                    confirmed,
                    result,
                    cancel,
                )?;
                None
            }
            None => None,
        };
        let store = Arc::new(handle.read_handle());
        let (snapshot, sequence) = super::baseline_validation::verified_snapshot(
            &store,
            &handle,
            &capture.source.source_id,
            current_result,
            cancel,
        )?;
        let (reference, categories) = selected.map_or_else(
            || (None, BTreeSet::new()),
            |(manifest, result)| {
                (
                    Some((result.reference, manifest.generation)),
                    manifest.covered_categories,
                )
            },
        );
        Ok(Self {
            store,
            snapshot: Arc::new(snapshot),
            sequence,
            _handle: handle,
            binding,
            scope: scope.clone(),
            case_root,
            reference,
            categories,
        })
    }

    pub fn reference(&self) -> Option<&AnalysisResultRef> {
        self.reference.as_ref().map(|(reference, _)| reference)
    }

    pub fn covered_categories(&self) -> &BTreeSet<String> {
        &self.categories
    }

    pub fn generation_name(&self) -> &str {
        self.store
            .path()
            .file_name()
            .and_then(std::ffi::OsStr::to_str)
            .expect("analysis baseline has a validated generation name")
    }

    pub(crate) fn store(&self) -> &SourceReadHandle {
        &self.store
    }

    pub(crate) fn snapshot(&self) -> &SourceReadSnapshot {
        &self.snapshot
    }

    pub(crate) fn confirmed_snapshot(&self) -> Option<Arc<SourceReadSnapshot>> {
        self.reference.as_ref().map(|_| Arc::clone(&self.snapshot))
    }

    pub(crate) fn read_scope(&self) -> &source_kernel::source_runtime::SourceReadScope {
        &self.scope
    }

    fn reuse_fence(&self) -> Result<RwLockWriteGuard<'_, ()>, AnalysisServiceError> {
        self.store
            .analysis_update_fence(self.sequence)
            .map_err(|error| match error {
                StorageError::WriteConflict => AnalysisServiceError::InvalidInput(
                    "analysis baseline records changed after validation".into(),
                ),
                error => super::native_output::clone_error(error),
            })
    }

    pub fn require_reused_generation(&self, generation: &str) -> Result<(), AnalysisServiceError> {
        if self.store.path().file_name() == Some(std::ffi::OsStr::new(generation)) {
            let _fence = self.reuse_fence()?;
        }
        Ok(())
    }

    pub(crate) fn require_input(
        &self,
        input: &AnalysisInput<'_>,
    ) -> Result<(), AnalysisServiceError> {
        if self.binding != source_kernel::source_runtime::binding_for_scope(input.scope())
            || self.case_root != input.case_root().canonicalize()?
        {
            return Err(AnalysisServiceError::InvalidInput(
                "analysis baseline differs from its bound input".into(),
            ));
        }
        Ok(())
    }

    pub(crate) fn permits_checkpoints(
        &self,
        connection: &(impl persistence_source::SourceReadAccess + ?Sized),
    ) -> Result<bool, AnalysisServiceError> {
        if self
            .reference
            .as_ref()
            .is_none_or(|(_, generation)| generation != self.generation_name())
        {
            return Ok(false);
        }
        let current_generation = persistence_source::control::generation_name(connection)?;
        if self.generation_name() == current_generation {
            let _fence = self.reuse_fence()?;
            return Ok(true);
        }
        Ok(false)
    }
}

fn verified_case_root(
    connection: &(impl CaseReadAccess + ?Sized),
    root: &Path,
) -> Result<PathBuf, AnalysisServiceError> {
    let case_root = root.canonicalize()?;
    let database = connection.database_path().ok_or_else(|| {
        AnalysisServiceError::InvalidInput("analysis baseline requires a case database".into())
    })?;
    if database.canonicalize()? != case_root.join("app.db").canonicalize()? {
        return Err(AnalysisServiceError::InvalidInput(
            "analysis baseline case connection differs from its workspace".into(),
        ));
    }
    Ok(case_root)
}

fn verify_confirmed_generation(
    root: &Path,
    source_id: &str,
    confirmed: &BaselineManifest,
    result: &AnalysisResult,
    cancel: &AtomicBool,
) -> Result<(), AnalysisServiceError> {
    let handle = persistence_source::runtime::open_source_generation_read_only(
        root,
        source_id,
        &confirmed.generation,
    )
    .map_err(|error| AnalysisServiceError::Other(error.to_string()))?;
    let manifest = handle
        .generation_manifest(source_id)
        .map_err(|error| AnalysisServiceError::Other(error.to_string()))?;
    if confirmed.catalog.immutable_data_digest != manifest.immutable_data_digest {
        return Err(AnalysisServiceError::InvalidInput(
            "confirmed analysis result manifest changed".into(),
        ));
    }
    super::baseline_validation::verified_snapshot(
        &handle.read_handle(),
        &handle,
        source_id,
        Some(result),
        cancel,
    )?;
    Ok(())
}

fn confirmed_baseline(
    connection: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    binding: &SourceBinding,
) -> Result<Option<(BaselineManifest, AnalysisResult)>, AnalysisServiceError> {
    let capture = binding.capture();
    let Some(row) = SourceCapabilityRepo::new(connection)
        .get(
            &capture.source.case_id,
            &capture.source.source_id,
            "artifacts",
        )?
        .filter(|row| matches!(row.state.as_str(), "ready" | "partial") && row.derived == 0)
    else {
        return Ok(None);
    };
    let receipt_id = row.result_receipt_id.as_deref().ok_or_else(|| {
        AnalysisServiceError::InvalidInput("confirmed artifact receipt is missing".into())
    })?;
    let receipts = StructureReceiptRepo::new(connection);
    let receipt = receipts
        .confirmed_snapshot(&capture.source.case_id, receipt_id)
        .map_err(|error| AnalysisServiceError::Other(error.to_string()))?
        .ok_or_else(|| {
            AnalysisServiceError::InvalidInput("artifact result is unconfirmed".into())
        })?;
    if !row.matches_receipt(&receipt) || receipt.source_revision != capture.source {
        return Err(AnalysisServiceError::InvalidInput(
            "artifact receipt source changed".into(),
        ));
    }
    if receipts
        .is_superseded_result(&capture.source.case_id, receipt_id)
        .map_err(|error| AnalysisServiceError::Other(error.to_string()))?
    {
        return Ok(None);
    }
    let result = read_analysis_result(root, &capture.source, receipt_id)
        .map_err(|error| AnalysisServiceError::Other(error.to_string()))?;
    if result.receipt != receipt {
        return Err(AnalysisServiceError::InvalidInput(
            "artifact result receipt differs".into(),
        ));
    }
    let output = <BaselineOutput as serde::Deserialize>::deserialize(&result.output)
        .map_err(|error| AnalysisServiceError::InvalidInput(error.to_string()))?;
    if row.result_generation_name.as_deref() != Some(output.manifest.generation.as_str()) {
        return Err(AnalysisServiceError::InvalidInput(
            "artifact result generation differs".into(),
        ));
    }
    Ok(Some((output.manifest, result)))
}
