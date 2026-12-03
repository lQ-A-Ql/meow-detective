mod pages;
mod source;
mod storage;

pub use pages::{ReadOnlySourcePageStorage, SourcePageStorage};

use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
};

use domain::structure::{SnapshotAnalysisReceipt, SourceRevisionRef};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use source::AnalysisSource;

const RECEIPT_PREFIX: &str = "snapshot-analysis-receipt-v1-";
const DIRECTORY_NAME: &str = "analysis-results";
const RECORD_KIND: &str = "snapshot_analysis_result";
pub(super) const BUILD_PREFIX: &str = ".analysis-result-build-";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalysisResultScope {
    PublishedGeneration,
    VerifiedPhysical,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AnalysisResultRef {
    pub source_id: String,
    pub receipt_id: String,
    pub output_sha256: String,
    pub manifest_sha256: String,
    pub generation_name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AnalysisResult {
    pub reference: AnalysisResultRef,
    pub receipt: SnapshotAnalysisReceipt,
    pub output: Value,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoredPayload<R = SnapshotAnalysisReceipt, O = Value> {
    receipt: R,
    output: O,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AnalysisBuildMarker {
    receipt_id: String,
    source_revision: SourceRevisionRef,
    generation_identity: String,
    scope_fingerprint: String,
    output_sha256: String,
    attempt_id: String,
    owner_id: String,
}

impl From<&SnapshotAnalysisReceipt> for AnalysisBuildMarker {
    fn from(receipt: &SnapshotAnalysisReceipt) -> Self {
        Self {
            receipt_id: receipt.id.clone(),
            source_revision: receipt.source_revision.clone(),
            generation_identity: receipt.generation_identity.clone(),
            scope_fingerprint: receipt.scope_fingerprint.clone(),
            output_sha256: receipt.output_sha256.clone(),
            attempt_id: receipt.attempt.attempt_id.clone(),
            owner_id: receipt.attempt.owner.clone(),
        }
    }
}

pub fn write_analysis_result(
    case_root: &Path,
    receipt: &SnapshotAnalysisReceipt,
    output: &Value,
) -> Result<AnalysisResultRef, AnalysisResultError> {
    write_analysis_result_with_scope(
        case_root,
        receipt,
        output,
        AnalysisResultScope::PublishedGeneration,
    )
}

pub fn write_analysis_result_with_scope(
    case_root: &Path,
    receipt: &SnapshotAnalysisReceipt,
    output: &Value,
    scope: AnalysisResultScope,
) -> Result<AnalysisResultRef, AnalysisResultError> {
    receipt.validate()?;
    validate_receipt_id(&receipt.id)?;
    verify_output(receipt, output)?;
    let source = AnalysisSource::acquire(case_root, &receipt.source_revision, scope)?;
    source.require_receipt_inputs(receipt)?;
    let final_path = source.result_path(&receipt.id, true)?;
    let _lock = acquire_build_lock(&source.lock_path(&receipt.id)?)?;
    if final_path.try_exists()? {
        let reference = reuse_final_result(&final_path, receipt, output)?;
        source.require_receipt_inputs(receipt)?;
        return Ok(reference);
    }
    let (build_path, complete) = prepare_build(&source, receipt, output)?;
    if !complete {
        storage::write(&build_path, receipt, output)?;
    }
    close_result_store(&build_path)?;
    publish_build(&build_path, &final_path)?;
    let reference = reuse_final_result(&final_path, receipt, output)?;
    source.require_receipt_inputs(receipt)?;
    Ok(reference)
}

pub fn read_analysis_result(
    case_root: &Path,
    source: &SourceRevisionRef,
    receipt_id: &str,
) -> Result<AnalysisResult, AnalysisResultError> {
    read_analysis_result_with_scope(
        case_root,
        source,
        receipt_id,
        AnalysisResultScope::PublishedGeneration,
    )
}

pub fn read_analysis_result_with_scope(
    case_root: &Path,
    source: &SourceRevisionRef,
    receipt_id: &str,
    scope: AnalysisResultScope,
) -> Result<AnalysisResult, AnalysisResultError> {
    validate_receipt_id(receipt_id)?;
    let source = AnalysisSource::acquire(case_root, source, scope)?;
    let (directory, _) = source.result_directory(receipt_id, false)?;
    let result = storage::read(&directory, source.revision(), receipt_id)?;
    source.require_receipt_inputs(&result.receipt)?;
    Ok(result)
}

#[derive(Debug, thiserror::Error)]
pub enum AnalysisResultError {
    #[error("analysis result receipt identity is unsafe")]
    InvalidReceiptId,
    #[error("analysis result directory is outside its source or is a link")]
    UnsafePath,
    #[error("analysis result source ownership does not match")]
    SourceOwnerMismatch,
    #[error("analysis result source dependency revisions do not match")]
    DependencyMismatch,
    #[error("analysis result input source has changed")]
    SourceChanged,
    #[error("analysis result input generation does not match its receipt")]
    GenerationMismatch,
    #[error("analysis result output digest does not match its receipt")]
    OutputDigestMismatch,
    #[error("analysis result envelope identity does not match")]
    EnvelopeMismatch,
    #[error("analysis result manifest does not match its payload or receipt")]
    ManifestMismatch,
    #[error("analysis result conflicts with immutable existing contents")]
    ContentConflict,
    #[error("another writer owns the analysis result build")]
    BuildBusy,
    #[error("analysis result build still has live storage handles")]
    BuildHandlesInUse,
    #[error(transparent)]
    Receipt(#[from] domain::structure::SnapshotAnalysisReceiptError),
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Storage(#[from] crate::fjall::FjallStorageError),
    #[error(transparent)]
    Runtime(#[from] crate::runtime::StorageRuntimeError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

fn acquire_build_lock(path: &Path) -> Result<File, AnalysisResultError> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => Err(AnalysisResultError::BuildBusy),
        Err(std::fs::TryLockError::Error(error)) => Err(error.into()),
    }
}

fn prepare_build(
    source: &AnalysisSource,
    receipt: &SnapshotAnalysisReceipt,
    output: &Value,
) -> Result<(PathBuf, bool), AnalysisResultError> {
    let path = source.build_path(&receipt.id, true)?;
    if path.try_exists()? {
        verify_build_marker(&path, receipt)?;
        match storage::read(&path, &receipt.source_revision, &receipt.id) {
            Ok(result) if result.receipt == *receipt && result.output == *output => {
                close_result_store(&path)?;
                return Ok((path, true));
            }
            Ok(_) => return Err(AnalysisResultError::ContentConflict),
            Err(_) => {
                close_result_store(&path)?;
                discard_build(&path)?;
            }
        }
    }
    fs::create_dir(&path)?;
    write_build_marker(&path, receipt)?;
    Ok((path, false))
}

fn write_build_marker(
    directory: &Path,
    receipt: &SnapshotAnalysisReceipt,
) -> Result<(), AnalysisResultError> {
    let marker = serde_json::to_vec(&AnalysisBuildMarker::from(receipt))?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(build_marker_path(directory)?)?;
    std::io::Write::write_all(&mut file, &marker)?;
    file.sync_all()?;
    Ok(())
}

fn verify_build_marker(
    directory: &Path,
    receipt: &SnapshotAnalysisReceipt,
) -> Result<(), AnalysisResultError> {
    let stored: AnalysisBuildMarker =
        serde_json::from_slice(&fs::read(build_marker_path(directory)?)?)?;
    if stored != AnalysisBuildMarker::from(receipt) {
        return Err(AnalysisResultError::UnsafePath);
    }
    Ok(())
}

fn discard_build(path: &Path) -> Result<(), AnalysisResultError> {
    let parent = path.parent().ok_or(AnalysisResultError::UnsafePath)?;
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(AnalysisResultError::UnsafePath);
    }
    if path.canonicalize()?.parent() != Some(parent.canonicalize()?.as_path()) {
        return Err(AnalysisResultError::UnsafePath);
    }
    let marker = build_marker_path(path)?;
    fs::remove_dir_all(path)?;
    if marker.try_exists()? {
        fs::remove_file(marker)?;
    }
    Ok(())
}

fn publish_build(build: &Path, final_path: &Path) -> Result<(), AnalysisResultError> {
    if final_path.try_exists()? {
        return Err(AnalysisResultError::ContentConflict);
    }
    if build.parent() != final_path.parent() {
        return Err(AnalysisResultError::UnsafePath);
    }
    let marker = build_marker_path(build)?;
    fs::rename(build, final_path)?;
    fs::remove_file(marker)?;
    Ok(())
}

fn build_marker_path(build: &Path) -> Result<PathBuf, AnalysisResultError> {
    let identifier = build
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix(BUILD_PREFIX))
        .ok_or(AnalysisResultError::UnsafePath)?;
    let parent = build.parent().ok_or(AnalysisResultError::UnsafePath)?;
    Ok(parent.join(format!(".analysis-result-marker-{identifier}.json")))
}

fn reuse_final_result(
    directory: &Path,
    receipt: &SnapshotAnalysisReceipt,
    output: &Value,
) -> Result<AnalysisResultRef, AnalysisResultError> {
    let result = storage::read(directory, &receipt.source_revision, &receipt.id)?;
    if result.receipt != *receipt || result.output != *output {
        return Err(AnalysisResultError::ContentConflict);
    }
    Ok(result.reference)
}

fn close_result_store(directory: &Path) -> Result<(), AnalysisResultError> {
    if crate::runtime::close_source_store_at_path(directory)?.is_none() {
        return Err(AnalysisResultError::BuildHandlesInUse);
    }
    Ok(())
}

fn validate_receipt_id(value: &str) -> Result<(), AnalysisResultError> {
    if !value.strip_prefix(RECEIPT_PREFIX).is_some_and(valid_sha256) {
        return Err(AnalysisResultError::InvalidReceiptId);
    }
    Ok(())
}

fn valid_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn verify_output(
    receipt: &SnapshotAnalysisReceipt,
    output: &Value,
) -> Result<(), AnalysisResultError> {
    if sha256(&serde_json::to_vec(output)?) != receipt.output_sha256 {
        return Err(AnalysisResultError::OutputDigestMismatch);
    }
    Ok(())
}

fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}
