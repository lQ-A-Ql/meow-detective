use super::{identity, load_source, DigestServiceError, DigestTarget};
use domain::CaseId;
use domain::{
    digest::{DigestResult, DigestResultsRequest},
    evidence_task::{DigestAlgorithm, DigestScope, DigestStatus, EvidenceDigest},
};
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
    load_source(conn, case, Some(&request.data_source_id))?;
    let file_id = request
        .file_ref
        .as_ref()
        .map(|file_ref| {
            let (global, scope) =
                crate::file_service::resolve_catalog_file_reference(conn, root, case, file_ref)?;
            if global.data_source_id.0 != request.data_source_id {
                return Err(DigestServiceError::InvalidInput);
            }
            scope
                .validate_cached()
                .map_err(crate::file_service::FileServiceError::from)?;
            Ok(global.encode().0)
        })
        .transpose()?;
    let records =
        persistence_sqlite::repositories::evidence_digest_repo::EvidenceDigestRepo::new(conn)
            .list(
                &case.0,
                &request.data_source_id,
                file_id.as_deref(),
                request.partition_index,
            )?;
    let mut fingerprints = BTreeMap::new();
    records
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
                        entry.insert(identity::snapshot(conn, root, case, &target)?.revision)
                    }
                };
            let stale = fingerprint.as_str() != record.source_revision;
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
        })
        .collect()
}
