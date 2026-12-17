use super::{identity, load_source, DigestServiceError, DigestTarget};
use domain::CaseId;
use domain::{
    digest::{DigestResult, DigestResultsRequest},
    evidence_task::{DigestAlgorithm, DigestScope, DigestStatus, EvidenceDigest},
};
use persistence_sqlite::{repositories::SourceRevisionRepo, CaseReadAccess, CaseReadView};
use source_kernel::source_runtime::SourceReadScope;
use std::path::Path;

pub fn list(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    case: &CaseId,
    request: DigestResultsRequest,
) -> Result<Vec<DigestResult>, DigestServiceError> {
    read_results(conn, root, case, request)?.finish()
}

// Keep the request's leases alive until all rows have been read and validated.
struct PendingResults<'case> {
    scope: Option<SourceReadScope>,
    source: Option<(CaseReadView<'case>, domain::structure::SourceRevisionRef)>,
    results: Vec<DigestResult>,
}

impl PendingResults<'_> {
    fn finish(self) -> Result<Vec<DigestResult>, DigestServiceError> {
        if let Some(scope) = &self.scope {
            scope.validate_full().map_err(identity::scope_error)?;
        }
        if let Some((connection, revision)) = &self.source {
            SourceRevisionRepo::new(connection).require_current(revision)?;
        }
        Ok(self.results)
    }
}

fn read_results<'case>(
    conn: &'case (impl CaseReadAccess + ?Sized),
    root: &Path,
    case: &CaseId,
    request: DigestResultsRequest,
) -> Result<PendingResults<'case>, DigestServiceError> {
    load_source(conn, case, Some(&request.data_source_id))?;
    let file = request
        .file_ref
        .as_ref()
        .map(|file_ref| {
            let (global, scope) =
                crate::file_service::resolve_catalog_file_reference(conn, root, case, file_ref)?;
            if global.data_source_id.0 != request.data_source_id {
                return Err(DigestServiceError::InvalidInput);
            }
            let scope =
                crate::file_service::bind_file_content_scope(conn, root, case, file_ref, scope)?;
            scope.validate_cached().map_err(identity::scope_error)?;
            Ok((global.encode().0, scope))
        })
        .transpose()?;
    let records = persistence_sqlite::repositories::EvidenceDigestRepo::new(conn).list(
        &case.0,
        &request.data_source_id,
        file.as_ref().map(|(id, _)| id.as_str()),
        request.partition_index,
    )?;
    let fingerprints = fingerprints(
        conn,
        root,
        case,
        &request.data_source_id,
        &records,
        file.as_ref(),
    )?;
    let results = records
        .into_iter()
        .map(|record| {
            let current = if record.file_id.is_some() {
                fingerprints.file.as_deref()
            } else {
                fingerprints
                    .source
                    .as_ref()
                    .map(|identity| identity.revision.as_str())
            }
            .ok_or(DigestServiceError::InvalidInput)?;
            let stale = current != record.source_revision;
            result(record, stale)
        })
        .collect::<Result<_, _>>()?;
    Ok(PendingResults {
        scope: file.map(|(_, scope)| scope),
        source: fingerprints
            .source
            .map(|identity| (conn.read(), identity.capture.source)),
        results,
    })
}

struct Fingerprints {
    file: Option<String>,
    source: Option<identity::DigestIdentity>,
}

fn fingerprints(
    conn: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    case: &CaseId,
    source_id: &str,
    records: &[persistence_sqlite::repositories::EvidenceDigestRecord],
    file: Option<&(String, SourceReadScope)>,
) -> Result<Fingerprints, DigestServiceError> {
    // A partition digest is bound to the same underlying source capture as a
    // whole-source digest. Observe that identity once, not once per partition.
    let source = records
        .iter()
        .any(|record| record.file_id.is_none())
        .then(|| {
            identity::snapshot(
                conn,
                root,
                case,
                &DigestTarget {
                    data_source_id: Some(source_id),
                    file_id: None,
                    partition_index: None,
                },
            )
        })
        .transpose()?;
    let file = if records.iter().any(|record| record.file_id.is_some()) {
        let (file_id, scope) = file.ok_or(DigestServiceError::InvalidInput)?;
        let target = DigestTarget {
            data_source_id: Some(source_id),
            file_id: Some(file_id),
            partition_index: None,
        };
        Some(identity::snapshot_bound_file(conn, root, case, &target, scope)?.revision)
    } else {
        None
    };
    Ok(Fingerprints { file, source })
}

fn result(
    record: persistence_sqlite::repositories::EvidenceDigestRecord,
    stale: bool,
) -> Result<DigestResult, DigestServiceError> {
    let scope = match record.scope.as_str() {
        "ContainerFile" => DigestScope::ContainerFile,
        "ContainerSet" => DigestScope::ContainerSet,
        "LogicalDisk" => DigestScope::LogicalDisk,
        "Partition" => DigestScope::Partition,
        "File" => DigestScope::File,
        "DerivedEvidence" => DigestScope::DerivedEvidence,
        _ => return Err(DigestServiceError::InvalidInput),
    };
    let algorithm = match record.algorithm.as_str() {
        "md5" => DigestAlgorithm::Md5,
        "sha1" => DigestAlgorithm::Sha1,
        "sha256" => DigestAlgorithm::Sha256,
        "sm3" => DigestAlgorithm::Sm3,
        _ => return Err(DigestServiceError::InvalidInput),
    };
    Ok(DigestResult {
        digest: EvidenceDigest {
            scope,
            algorithm,
            value: record.value,
            byte_length: record.byte_length,
            status: DigestStatus::Completed,
        },
        input_fingerprint: record.source_revision,
        stale,
    })
}

#[cfg(test)]
#[path = "../../tests/unit/digest_service/results.rs"]
mod tests;
