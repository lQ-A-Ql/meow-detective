//! Evidence revision derived from registered identity and bounded source metadata.

use super::{DigestServiceError, DigestTarget};
use domain::{structure::SourceCaptureRef, CaseId, DataSourceId, DataSourceKind, FileEntryId};
use persistence_source::repositories::FileRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use sha2::{Digest, Sha256};
use source_kernel::source_runtime::{binding_for_scope, SourceReadScope};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

pub struct DigestIdentity {
    pub capture: SourceCaptureRef,
    pub source_id: String,
    pub file_id: Option<String>,
    pub revision: String,
    pub(super) capture_matches_input: bool,
}

pub fn snapshot(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    case: &CaseId,
    target: &DigestTarget<'_>,
) -> Result<DigestIdentity, DigestServiceError> {
    if let Some(id) = target.file_id {
        let global = persistence_source::control::GlobalFileId::parse(&FileEntryId(id.to_owned()))
            .map_err(|_| DigestServiceError::InvalidInput)?;
        if target
            .data_source_id
            .is_some_and(|source| source != global.data_source_id.0)
        {
            return Err(DigestServiceError::InvalidInput);
        }
        let id = global.encode().0;
        return snapshot_files(conn, root, case, &global.data_source_id, &[&id])?
            .remove(&id)
            .ok_or(DigestServiceError::NotFound);
    }
    let source_id = DataSourceId(
        target
            .data_source_id
            .ok_or(DigestServiceError::InvalidInput)?
            .to_owned(),
    );
    let (hasher, _, capture, capture_matches_input) = source_base(conn, case, &source_id, true)?;
    Ok(DigestIdentity {
        capture,
        source_id: source_id.0,
        file_id: None,
        revision: hex::encode(hasher.finalize()),
        capture_matches_input,
    })
}

/// Recheck one source/partition batch against the same metadata identity it used for
/// its stale flags, without recalculating the evidence content digest.
pub(super) fn validate_source_snapshot(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    observed: &DigestIdentity,
) -> Result<(), DigestServiceError> {
    let source = &observed.capture.source;
    // Reject a changed registration before traversing a potentially large directory.
    SourceRevisionRepo::new(conn).require_current(source)?;
    let case = CaseId(source.case_id.clone());
    let source_id = DataSourceId(source.source_id.clone());
    let (hasher, _, _, capture_matches_input) =
        source_base_with_capture(conn, &case, &source_id, true, Some(&observed.capture))?;
    if hex::encode(hasher.finalize()) != observed.revision
        || capture_matches_input != observed.capture_matches_input
    {
        return Err(DigestServiceError::EvidenceChanged);
    }
    Ok(())
}

pub fn snapshot_files(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    case: &CaseId,
    source_id: &DataSourceId,
    ids: &[&str],
) -> Result<BTreeMap<String, DigestIdentity>, DigestServiceError> {
    if ids.is_empty() {
        return Ok(BTreeMap::new());
    }
    if ids.len() > 500 {
        return Err(DigestServiceError::InvalidInput);
    }
    let files = ids
        .iter()
        .map(|id| persistence_source::control::GlobalFileId::parse(&FileEntryId((*id).to_owned())))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| DigestServiceError::InvalidInput)?;
    if files.iter().any(|file| file.data_source_id != *source_id) {
        return Err(DigestServiceError::InvalidInput);
    }
    let source =
        source_kernel::source_db::open_ready_source_read_only_by_id(conn, root, case, source_id)
            .map_err(crate::file_service::FileServiceError::from)?;
    let local_ids = files
        .iter()
        .map(|file| file.local_id.clone())
        .collect::<Vec<_>>();
    let entries = FileRepo::new(&source.connection).find_by_ids(&local_ids)?;
    let (base, kind, capture, capture_matches_input) = source_base(conn, case, source_id, false)?;
    let scope = crate::source_runtime::content::acquire_catalog_scope(conn, root, &capture.source)
        .map_err(crate::file_service::FileServiceError::from)?;
    let mut context =
        crate::file_service::SourceReadContext::new_bound(&source.connection, conn, root, scope)?;
    let mut identities = BTreeMap::new();
    for file in files {
        let entry = entries
            .get(&file.local_id.0)
            .ok_or(DigestServiceError::NotFound)?;
        let mut hasher = base.clone();
        hash_file_entry(&mut hasher, entry);
        if kind == DataSourceKind::LogicalDirectory {
            let path =
                crate::file_service::get_file_path_for_entry(&mut context, &file.local_id.0)?;
            hash_metadata(&mut hasher, &path)?;
        }
        let canonical = file.encode().0;
        identities.insert(
            canonical.clone(),
            DigestIdentity {
                capture: capture.clone(),
                source_id: source_id.0.clone(),
                file_id: Some(canonical),
                revision: hex::encode(hasher.finalize()),
                capture_matches_input,
            },
        );
    }
    Ok(identities)
}

/// Resolve a file identity through the scope accepted at the request boundary.
pub(super) fn snapshot_bound_file(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    case: &CaseId,
    target: &DigestTarget<'_>,
    scope: &SourceReadScope,
) -> Result<DigestIdentity, DigestServiceError> {
    let id = target.file_id.ok_or(DigestServiceError::InvalidInput)?;
    let file = persistence_source::control::GlobalFileId::parse(&FileEntryId(id.to_owned()))
        .map_err(|_| DigestServiceError::InvalidInput)?;
    if scope.source().case_id != case.0
        || scope.source().source_id != file.data_source_id.0
        || target
            .data_source_id
            .is_some_and(|source| source != file.data_source_id.0)
    {
        return Err(DigestServiceError::InvalidInput);
    }
    let source = scope.open_control_reader().map_err(scope_error)?;
    let entry = FileRepo::new(&source)
        .find_by_id(&file.local_id)?
        .ok_or(DigestServiceError::NotFound)?;
    let binding = binding_for_scope(scope);
    let (mut hasher, kind, capture, capture_matches_input) = source_base_with_capture(
        conn,
        case,
        &file.data_source_id,
        false,
        Some(binding.capture()),
    )?;
    let mut context =
        crate::file_service::SourceReadContext::new_bound(&source, conn, root, scope.clone())
            .map_err(DigestServiceError::from)?;
    hash_file_entry(&mut hasher, &entry);
    if kind == DataSourceKind::LogicalDirectory {
        let path = crate::file_service::get_file_path_for_entry(&mut context, &file.local_id.0)
            .map_err(DigestServiceError::from)?;
        hash_metadata(&mut hasher, &path)?;
    }
    scope.validate_full().map_err(scope_error)?;
    Ok(DigestIdentity {
        capture,
        source_id: file.data_source_id.0.clone(),
        file_id: Some(file.encode().0),
        revision: hex::encode(hasher.finalize()),
        capture_matches_input,
    })
}

pub(super) fn scope_error(error: std::io::Error) -> DigestServiceError {
    error.into()
}

fn hash_file_entry(hasher: &mut Sha256, entry: &domain::FileEntry) {
    hasher.update(b"file\0");
    hasher.update(entry.id.0.as_bytes());
    hasher.update(entry.path.as_bytes());
    hasher.update(entry.size.unwrap_or_default().to_le_bytes());
    hasher.update(
        format!(
            "{:?}:{:?}:{:?}",
            entry.entry_type, entry.modified_at, entry.changed_at
        )
        .as_bytes(),
    );
}

fn source_base(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case: &CaseId,
    source_id: &DataSourceId,
    include_tree: bool,
) -> Result<(Sha256, DataSourceKind, SourceCaptureRef, bool), DigestServiceError> {
    source_base_with_capture(conn, case, source_id, include_tree, None)
}

fn source_base_with_capture(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case: &CaseId,
    source_id: &DataSourceId,
    include_tree: bool,
    expected: Option<&SourceCaptureRef>,
) -> Result<(Sha256, DataSourceKind, SourceCaptureRef, bool), DigestServiceError> {
    let source = DataSourceRepo::new(conn)
        .find_by_case(case)?
        .into_iter()
        .find(|source| source.id == *source_id)
        .ok_or(DigestServiceError::NotFound)?;
    let mut hasher = Sha256::new();
    hasher.update(b"evidence-revision-v3\0");
    hasher.update(case.0.as_bytes());
    hasher.update(source.id.0.as_bytes());
    hasher.update(format!("{:?}", source.kind).as_bytes());
    if let Some(storage) = DataSourceRepo::new(conn).find_storage(source_id)? {
        hasher.update(storage.source_db_rel_path.unwrap_or_default().as_bytes());
        hasher.update(storage.schema_version.unwrap_or_default().as_bytes());
    }
    if source.kind == DataSourceKind::NestedRange {
        let locator = persistence_sqlite::repositories::NestedEvidenceRepo::new(conn)
            .find_range(source_id)?
            .ok_or(DigestServiceError::NotFound)?;
        hasher.update(locator.revision.as_bytes());
        hasher.update(locator.length.to_le_bytes());
        let (capture, capture_matches_input) = capture(conn, case, source_id, None, expected)?;
        hasher.update(serde_json::to_vec(&capture).map_err(|_| DigestServiceError::InvalidInput)?);
        return Ok((hasher, source.kind, capture, capture_matches_input));
    }
    hash_metadata(&mut hasher, &source.source_path)?;
    if include_tree && source.source_path.is_dir() {
        hash_tree(&mut hasher, &source.source_path)?;
    }
    let physical_paths = if source.kind == DataSourceKind::Raw {
        let reader = evidence_core::RawImageReader::open(&source.source_path).map_err(io_error)?;
        for parent in reader.backing_paths() {
            hash_metadata(&mut hasher, parent)?;
        }
        Some(reader.backing_paths().to_vec())
    } else if source.kind == DataSourceKind::E01 {
        let paths = crate::hash_service::volumes::discover_e01_segments(&source.source_path)
            .map_err(io_error)?;
        for part in &paths {
            hash_metadata(&mut hasher, part)?;
        }
        Some(paths)
    } else if source.kind == DataSourceKind::AndroidSparse {
        Some(vec![source.source_path.clone()])
    } else {
        None
    };
    let (capture, capture_matches_input) =
        capture(conn, case, source_id, physical_paths.as_deref(), expected)?;
    hasher.update(serde_json::to_vec(&capture).map_err(|_| DigestServiceError::InvalidInput)?);
    Ok((hasher, source.kind, capture, capture_matches_input))
}

fn capture(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case: &CaseId,
    source_id: &DataSourceId,
    physical_paths: Option<&[PathBuf]>,
    expected: Option<&SourceCaptureRef>,
) -> Result<(SourceCaptureRef, bool), DigestServiceError> {
    let revisions = SourceRevisionRepo::new(conn);
    let (source, content) = if let Some(expected) = expected {
        if expected.source.case_id != case.0 || expected.source.source_id != source_id.0 {
            return Err(DigestServiceError::InvalidInput);
        }
        revisions.require_current(&expected.source)?;
        let content = revisions
            .find_revision(&expected.source)?
            .ok_or(DigestServiceError::NotFound)?;
        if content.acquisition_id != expected.acquisition_id {
            return Err(DigestServiceError::EvidenceChanged);
        }
        (expected.source.clone(), content)
    } else {
        let (source, content) = revisions.current(&case.0, &source_id.0)?;
        revisions.require_current(&source)?;
        (source, content)
    };
    let capture_matches_input = if let Some(paths) = physical_paths {
        let current =
            crate::source_runtime::snapshot::SourceSnapshot::capture(paths).map_err(io_error)?;
        content.metadata_identity.as_deref() == Some(current.metadata_identity().as_str())
    } else {
        true
    };
    let capture = SourceCaptureRef::new(source, content.acquisition_id)
        .map_err(|_| DigestServiceError::InvalidInput)?;
    Ok((capture, capture_matches_input))
}

fn hash_metadata(hash: &mut Sha256, path: &Path) -> Result<(), DigestServiceError> {
    let metadata = std::fs::metadata(path).map_err(io_error)?;
    hash.update(path.as_os_str().to_string_lossy().as_bytes());
    hash.update(metadata.len().to_le_bytes());
    let modified = metadata.modified().map_err(io_error)?;
    hash.update(format!("{modified:?}").as_bytes());
    hash_native_identity(hash, path)?;
    Ok(())
}

fn hash_native_identity(hash: &mut Sha256, path: &Path) -> Result<(), DigestServiceError> {
    let identity = source_kernel::source_runtime::physical_file_identity(path).map_err(io_error)?;
    hash.update((identity.len() as u64).to_le_bytes());
    hash.update(identity);
    Ok(())
}

fn io_error(error: std::io::Error) -> DigestServiceError {
    DigestServiceError::Hash(crate::hash_service::EvidenceHashError::Io {
        operation: "inspect evidence revision",
        kind: error.kind(),
    })
}

// A directory mtime does not change when an existing child's bytes change.
// Walk deterministically without following symlinks and fail rather than issue
// an unverifiable revision if the bounded metadata inventory is exceeded.
fn hash_tree(hash: &mut Sha256, root: &Path) -> Result<(), DigestServiceError> {
    let mut pending = vec![root.to_path_buf()];
    let mut count = 0usize;
    while let Some(directory) = pending.pop() {
        let mut paths = std::fs::read_dir(directory)
            .map_err(io_error)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(io_error)?;
        paths.sort();
        for path in paths {
            count += 1;
            if count > 1_000_000 {
                return Err(DigestServiceError::Unsupported);
            }
            let metadata = std::fs::symlink_metadata(&path).map_err(io_error)?;
            hash.update(path.as_os_str().to_string_lossy().as_bytes());
            hash.update(metadata.len().to_le_bytes());
            hash.update(format!("{:?}", metadata.modified().map_err(io_error)?).as_bytes());
            if !metadata.file_type().is_symlink() {
                hash_native_identity(hash, &path)?;
            }
            if metadata.is_dir() {
                pending.push(path);
            }
        }
    }
    Ok(())
}
