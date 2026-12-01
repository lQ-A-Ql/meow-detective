use crate::file_service::FileServiceError;
use crate::source_db::{self, GlobalFileId};
use domain::{
    DataSourceHashStatus, DataSourceId, DataSourcePlatform, DataSourceProvenanceStatus, EntryType,
    FileEntry,
};
use persistence_source::repositories::file_repo::FileRepo;
use persistence_sqlite::repositories::datasource_repo::{DataSourceRepo, DataSourceStorage};
use rusqlite::Connection;
use std::path::Path;
use transport::dto::{DataSourceSummaryDto, RecentObjectDto};

pub fn get_data_sources_real(
    conn: &Connection,
    case_id: &domain::CaseId,
) -> Result<Vec<DataSourceSummaryDto>, FileServiceError> {
    let ds_repo = DataSourceRepo::new(conn);
    let file_repo = FileRepo::new(conn);
    let sources = ds_repo.find_by_case(case_id)?;

    let mut summaries = sources
        .into_iter()
        .map(|source| {
            let storage = ds_repo.find_storage(&source.id)?.ok_or_else(|| {
                FileServiceError::other(format!(
                    "data source {} is missing storage metadata",
                    source.id.0
                ))
            })?;
            let platform = required_data_source_platform(&storage)?;
            let processing = crate::processing_phase_service::get_data_source_processing_summary(
                conn, &source.id,
            )?;
            let original_disk_sha256 = original_disk_sha256(conn, case_id, &source.id.0)?;
            let (partitions, gpt_disk_guid) =
                super::partition_identity::summaries(conn, &source.id.0)?;
            let linux_root_mounts = if platform == "linux" {
                super::linux_root_mounts::collect(conn, &source.id, &partitions, |id, length| {
                    super::read_file_bytes_for_case(conn, id, 0, length)
                })?
            } else {
                Vec::new()
            };

            Ok(DataSourceSummaryDto {
                id: source.id.0.clone(),
                name: source.name,
                kind: source.kind.to_string(),
                source_path: source.source_path.display().to_string(),
                imported_at: source.imported_at.to_rfc3339(),
                file_count: file_repo.count_by_data_source(&source.id).ok(),
                storage_model: Some(storage.storage_model),
                source_db_rel_path: storage.source_db_rel_path,
                index_rel_path: storage.index_rel_path,
                staging_rel_path: storage.staging_rel_path,
                platform,
                profile: storage.profile,
                import_state: Some(storage.import_state),
                schema_version: storage.schema_version,
                last_error: storage.last_error,
                processing,
                source_hash: source.provenance.source_hash_sha256,
                hash_status: Some(data_source_hash_status_label(
                    &source.provenance.hash_status,
                )),
                original_disk_hash_status: Some(
                    if original_disk_sha256.is_some() {
                        "ready"
                    } else {
                        "unknown"
                    }
                    .to_string(),
                ),
                original_disk_sha256,
                canonical_path: source
                    .provenance
                    .canonical_source_path
                    .map(|path| path.display().to_string()),
                evidence_size: source.provenance.evidence_size,
                reader_kind: source.provenance.reader_kind,
                provenance_status: Some(data_source_provenance_status_label(
                    &source.provenance.provenance_status,
                )),
                warnings: source.provenance.warnings,
                partitions,
                gpt_disk_guid,
                linux_root_mounts,
                derivation: None,
            })
        })
        .collect::<Result<Vec<_>, FileServiceError>>()?;
    super::data_source_derivation::enrich_data_source_derivations(
        conn,
        &case_id.0,
        &mut summaries,
    )?;
    Ok(summaries)
}

fn original_disk_sha256(
    conn: &Connection,
    case_id: &domain::CaseId,
    source_id: &str,
) -> Result<Option<String>, FileServiceError> {
    Ok(
        persistence_sqlite::repositories::evidence_digest_repo::EvidenceDigestRepo::new(conn)
            .list(&case_id.0, source_id, None, None)?
            .into_iter()
            .find(|record| {
                record.scope == "LogicalDisk"
                    && record.algorithm == "sha256"
                    && record.status == "completed"
            })
            .map(|record| record.value),
    )
}

pub(crate) fn required_data_source_platform(
    storage: &DataSourceStorage,
) -> Result<String, FileServiceError> {
    DataSourcePlatform::parse_explicit(&storage.platform)
        .map(|platform| platform.as_storage_str().to_string())
        .map_err(|error| FileServiceError::other(error.to_string()))
}

pub(crate) fn data_source_hash_status_label(status: &DataSourceHashStatus) -> String {
    match status {
        DataSourceHashStatus::Unknown => "unknown",
        DataSourceHashStatus::Pending => "pending",
        DataSourceHashStatus::Hashed => "hashed",
        DataSourceHashStatus::Failed => "failed",
        DataSourceHashStatus::Unavailable => "unavailable",
    }
    .to_string()
}

pub(crate) fn data_source_provenance_status_label(status: &DataSourceProvenanceStatus) -> String {
    match status {
        DataSourceProvenanceStatus::Unknown => "unknown",
        DataSourceProvenanceStatus::Recorded => "recorded",
        DataSourceProvenanceStatus::Partial => "partial",
        DataSourceProvenanceStatus::Failed => "failed",
    }
    .to_string()
}

pub fn rename_data_source_real(
    conn: &Connection,
    data_source_id: &str,
    name: &str,
) -> Result<(), FileServiceError> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(FileServiceError::invalid_input(
            "Data source name cannot be empty",
        ));
    }

    DataSourceRepo::new(conn).rename(&DataSourceId(data_source_id.to_string()), trimmed)?;
    Ok(())
}

pub fn get_recent_objects_real(
    conn: &Connection,
) -> Result<Vec<RecentObjectDto>, FileServiceError> {
    let file_repo = FileRepo::new(conn);
    let roots = file_repo.find_root_entries()?;
    let mut recent = Vec::new();
    let mut queue: std::collections::VecDeque<FileEntry> = roots.into();

    while let Some(entry) = queue.pop_front() {
        if entry.entry_type == EntryType::Directory {
            let children = file_repo.find_children(&entry.id)?;
            queue.extend(children);
            continue;
        }

        let timestamp = entry
            .modified_at
            .or(entry.created_at)
            .or(entry.accessed_at)
            .map(|dt| dt.to_rfc3339())
            .unwrap_or_else(|| "-".to_string());

        recent.push(RecentObjectDto {
            id: entry.id.0.clone(),
            title: entry.name.clone(),
            detail: if entry.path.is_empty() {
                entry.name.clone()
            } else {
                entry.path.clone()
            },
            time: timestamp,
            kind: "file".to_string(),
        });

        if recent.len() >= 8 {
            break;
        }
    }

    Ok(recent)
}

pub fn get_recent_objects_for_case(
    case_conn: &Connection,
    case_root: &Path,
    case_id: &domain::CaseId,
) -> Result<Vec<RecentObjectDto>, FileServiceError> {
    let mut recent = Vec::new();

    for (source, _) in source_db::ready_data_sources(case_conn, case_id)? {
        let source_conn = source_db::open_ready_source_read_only_by_id(
            case_conn, case_root, case_id, &source.id,
        )?;
        let mut source_recent = get_recent_objects_real(&source_conn.connection)?;
        for item in &mut source_recent {
            item.id = GlobalFileId::new(source.id.clone(), domain::FileEntryId(item.id.clone()))
                .encode()
                .0;
            item.detail = format!("{} · {}", source.name, item.detail);
        }
        recent.extend(source_recent);
    }

    recent.sort_by(|a, b| b.time.cmp(&a.time).then_with(|| a.id.cmp(&b.id)));
    recent.truncate(8);
    Ok(recent)
}
