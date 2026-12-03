use super::registry::{DiscoveryCursor, DiscoverySnapshot, MAX_RETAINED_BYTES};
use super::{mapping, RegistryBrowserContext, RegistryBrowserError, RegistryBrowserRegistry};
use domain::DataSourceId;
use persistence_source::repositories::{artifact_repo::ArtifactRepo, file_repo::FileRepo};
use std::sync::Arc;
use transport::dto::{RegistryHiveListRequestDto, RegistryHivePageDto};

pub fn list_hives(
    registry: &RegistryBrowserRegistry,
    ctx: &RegistryBrowserContext<'_>,
    request: RegistryHiveListRequestDto,
) -> Result<RegistryHivePageDto, RegistryBrowserError> {
    let limit = mapping::page_limit(request.limit)?;
    if request.data_source_id.len() > 256 {
        return Err(RegistryBrowserError::InvalidRequest);
    }
    let source = DataSourceId(request.data_source_id);
    let (snapshot, start) = if let Some(id) = request.cursor {
        ctx.validate_source(&source)?;
        let revision = ctx.revision(&source)?;
        let state = registry.lock()?;
        let cursor = state
            .discovery_cursors
            .get(&id)
            .ok_or(RegistryBrowserError::InvalidRequest)?;
        if cursor.snapshot.case_id != ctx.case_id.0
            || cursor.snapshot.source_id != source.0
            || cursor.snapshot.revision != revision
        {
            return Err(RegistryBrowserError::InvalidRequest);
        }
        (cursor.snapshot.clone(), cursor.start)
    } else {
        let conn = ctx.source(&source)?;
        let revision = ctx.revision(&source)?;
        let entries = hive_entries(&conn, &FileRepo::new(&conn), &source)?;
        let hives = entries.iter().map(mapping::descriptor).collect();
        if ctx.revision(&source)? != revision {
            return Err(RegistryBrowserError::ExpiredSession);
        }
        (
            Arc::new(DiscoverySnapshot::new(
                ctx.case_id.0.clone(),
                source.0.clone(),
                revision,
                hives,
            )),
            0,
        )
    };
    let revision = snapshot.revision.clone();
    let total_count = snapshot.hives.len();
    let end = (start + limit).min(total_count);
    let hives = snapshot.hives[start..end].to_vec();
    let next_cursor = if end < total_count {
        let id = uuid::Uuid::new_v4().to_string();
        let mut state = registry.lock()?;
        if state.discovery_cursors.len() >= 4096
            || start == 0 && state.bytes().saturating_add(snapshot.bytes) > MAX_RETAINED_BYTES
        {
            return Err(RegistryBrowserError::Busy);
        }
        state.discovery_cursors.insert(
            id.clone(),
            DiscoveryCursor {
                snapshot,
                start: end,
            },
        );
        Some(id)
    } else {
        None
    };
    Ok(RegistryHivePageDto {
        source_revision: revision,
        coverage: mapping::coverage(total_count as u64, hives.len(), 0, false),
        hives,
        diagnostics: Vec::new(),
        next_cursor,
    })
}

fn hive_entries(
    conn: &rusqlite::Connection,
    repo: &FileRepo<'_>,
    source: &DataSourceId,
) -> Result<Vec<domain::FileEntry>, RegistryBrowserError> {
    let artifacts = ArtifactRepo::new(conn)
        .list_by_family(Some("RegistryHive"))
        .map_err(|_| RegistryBrowserError::SourceUnavailable)?;
    let mut entries = Vec::new();
    for artifact in artifacts {
        let Some(id) = artifact.source_object_id else {
            continue;
        };
        let Some(entry) = repo
            .find_by_id(&id)
            .map_err(|_| RegistryBrowserError::SourceUnavailable)?
        else {
            continue;
        };
        if entry.data_source_id == *source && !entry.deleted && !entry.is_directory() {
            entries.push(entry);
        }
    }
    entries.sort_by(|left, right| {
        left.path
            .cmp(&right.path)
            .then_with(|| left.id.0.cmp(&right.id.0))
    });
    entries.dedup_by(|left, right| left.id == right.id);
    Ok(entries)
}
