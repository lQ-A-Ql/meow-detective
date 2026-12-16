use crate::file_service::FileServiceError;
use crate::source_db;
use domain::{evidence_lineage::EvidenceRef, source_query::RecentObject};
use domain::{
    DataSourceHashStatus, DataSourceId, DataSourcePlatform, DataSourceProvenanceStatus, EntryType,
    FileEntry,
};
use persistence_source::control::GlobalFileId;
use persistence_source::repositories::file_repo::FileRepo;
use persistence_source::SourceReadAccess;
use persistence_sqlite::repositories::datasource_repo::{DataSourceRepo, DataSourceStorage};
use persistence_sqlite::{CaseReadAccess, CaseWriteAccess};
use std::path::Path;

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
    conn: &(impl CaseWriteAccess + ?Sized),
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

fn get_recent_objects_real(
    conn: &(impl SourceReadAccess + ?Sized),
) -> Result<Vec<RecentObject>, FileServiceError> {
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

        recent.push(RecentObject {
            id: entry.id.0.clone(),
            title: entry.name.clone(),
            detail: if entry.path.is_empty() {
                entry.name.clone()
            } else {
                entry.path.clone()
            },
            time: timestamp,
            kind: "file".to_string(),
            file_ref: None,
        });

        if recent.len() >= 8 {
            break;
        }
    }

    Ok(recent)
}

pub fn get_recent_objects_for_case(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &domain::CaseId,
) -> Result<Vec<RecentObject>, FileServiceError> {
    let mut recent = Vec::new();

    for (source, _) in source_db::ready_data_sources(case_conn, case_id)? {
        let revision =
            persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
                case_conn,
            )
            .current(&case_id.0, &source.id.0)?
            .0;
        let scope =
            crate::source_runtime::content::acquire_catalog_scope(case_conn, case_root, &revision)?;
        let generation = scope.generation_ref()?;
        let source_conn = source_db::open_ready_source_read_only_by_id(
            case_conn, case_root, case_id, &source.id,
        )?;
        let mut source_recent = get_recent_objects_real(&source_conn.connection)?;
        for item in &mut source_recent {
            item.file_ref = Some(
                EvidenceRef::file(generation.clone(), domain::FileEntryId(item.id.clone()))
                    .map_err(|error| FileServiceError::invalid_input(error.to_string()))?,
            );
            item.id = GlobalFileId::new(source.id.clone(), domain::FileEntryId(item.id.clone()))
                .encode()
                .0;
            item.detail = format!("{} · {}", source.name, item.detail);
        }
        scope.validate_cached()?;
        recent.extend(source_recent);
    }

    recent.sort_by(|a, b| b.time.cmp(&a.time).then_with(|| a.id.cmp(&b.id)));
    recent.truncate(8);
    Ok(recent)
}
