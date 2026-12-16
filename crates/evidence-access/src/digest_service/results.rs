use super::{identity, load_source, DigestServiceError, DigestTarget};
use domain::CaseId;
use domain::{
    digest::{DigestResult, DigestResultsRequest},
    evidence_task::{DigestAlgorithm, DigestScope, DigestStatus, EvidenceDigest},
};
use source_kernel::source_runtime::SourceReadScope;
use std::{
    collections::{btree_map::Entry, BTreeMap},
    path::Path,
};

pub fn list(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    case: &CaseId,
    request: DigestResultsRequest,
) -> Result<Vec<DigestResult>, DigestServiceError> {
    read_results(conn, root, case, request)?.finish()
}

// Keep the request's leases alive until all rows have been read and validated.
struct PendingResults {
    scope: Option<SourceReadScope>,
    results: Vec<DigestResult>,
}

impl PendingResults {
    fn finish(self) -> Result<Vec<DigestResult>, DigestServiceError> {
        if let Some(scope) = &self.scope {
            scope.validate_full().map_err(identity::scope_error)?;
        }
        Ok(self.results)
    }
}

fn read_results(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    case: &CaseId,
    request: DigestResultsRequest,
) -> Result<PendingResults, DigestServiceError> {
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
    let mut fingerprints = BTreeMap::new();
    let results = records
        .into_iter()
        .map(|record| {
            let target = DigestTarget {
                data_source_id: record.data_source_id.as_deref(),
                file_id: record.file_id.as_deref(),
                partition_index: record.partition_index,
            };
            let fingerprint =
                match fingerprints.entry((record.file_id.clone(), record.partition_index)) {
                    Entry::Occupied(entry) => entry.into_mut(),
                    Entry::Vacant(entry) => {
                        let current = if let Some((_, scope)) = &file {
                            if target.file_id.is_some() {
                                identity::snapshot_bound_file(conn, root, case, &target, scope)?
                            } else {
                                identity::snapshot(conn, root, case, &target)?
                            }
                        } else {
                            identity::snapshot(conn, root, case, &target)?
                        };
                        entry.insert(current.revision)
                    }
                };
            let stale = fingerprint.as_str() != record.source_revision;
            result(record, stale)
        })
        .collect::<Result<_, _>>()?;
    Ok(PendingResults {
        scope: file.map(|(_, scope)| scope),
        results,
    })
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
