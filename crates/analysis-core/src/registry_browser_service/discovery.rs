use super::registry::{DiscoveryCursor, DiscoverySnapshot, MAX_RETAINED_BYTES};
use super::{mapping, RegistryBrowserContext, RegistryBrowserError, RegistryBrowserRegistry};
use domain::registry_browser::{
    RegistryHiveListRequest, RegistryHivePage, RegistryPageSizing, MAX_REGISTRY_PAGE_BYTES,
};
use domain::DataSourceId;
use persistence_source::repositories::ArtifactRepo;
use persistence_source::repositories::FileRepo;
use std::sync::Arc;

pub fn list_hives(
    registry: &RegistryBrowserRegistry,
    ctx: &RegistryBrowserContext<'_>,
    request: RegistryHiveListRequest,
    sizing: RegistryPageSizing,
) -> Result<RegistryHivePage, RegistryBrowserError> {
    let limit = mapping::page_limit(request.limit)?;
    ctx.validate_revision(&request.source)?;
    let source = DataSourceId(request.source.source_id.clone());
    let (snapshot, start) = if let Some(id) = request.cursor {
        ctx.validate_source(&source)?;
        let state = registry.lock()?;
        let cursor = state
            .discovery_cursors
            .get(&id)
            .ok_or(RegistryBrowserError::InvalidRequest)?;
        if cursor.snapshot.case_id != ctx.case_id.0
            || cursor.snapshot.source_id != source.0
            || cursor.snapshot.scope.source() != &request.source
            || cursor.snapshot.fingerprint != ctx.fingerprint(&cursor.snapshot.scope)?
        {
            return Err(RegistryBrowserError::InvalidRequest);
        }
        cursor
            .snapshot
            .scope
            .validate_cached()
            .map_err(|_| RegistryBrowserError::ExpiredSession)?;
        (cursor.snapshot.clone(), cursor.start)
    } else {
        let conn = ctx.source(&source)?;
        let scope = evidence_access::source_runtime::content::acquire_catalog_scope(
            &ctx.case_conn,
            ctx.case_root,
            &request.source,
        )
        .map_err(|_| RegistryBrowserError::ExpiredSession)?;
        let generation = scope
            .generation_ref()
            .map_err(|_| RegistryBrowserError::ExpiredSession)?;
        let fingerprint = ctx.fingerprint(&scope)?;
        let entries = hive_entries(&conn, &source)?;
        let hives = entries
            .iter()
            .map(|entry| mapping::descriptor(entry, &generation))
            .collect::<Result<Vec<_>, _>>()?;
        scope
            .validate_full()
            .map_err(|_| RegistryBrowserError::ExpiredSession)?;
        if ctx.fingerprint(&scope)? != fingerprint {
            return Err(RegistryBrowserError::ExpiredSession);
        }
        (
            Arc::new(DiscoverySnapshot::new(scope, fingerprint, hives)),
            0,
        )
    };
    let revision = snapshot.scope.source().clone();
    let fingerprint = snapshot.fingerprint.clone();
    let total_count = snapshot.hives.len();
    let end = (start + limit).min(total_count);
    let hives = snapshot.hives[start..end].to_vec();
    let result = RegistryHivePage {
        source_revision: revision,
        input_fingerprint: fingerprint,
        coverage: mapping::coverage(total_count as u64, hives.len(), 0, false),
        hives,
        diagnostics: Vec::new(),
        next_cursor: (end < total_count).then(|| uuid::Uuid::new_v4().to_string()),
    };
    if (sizing.hives_response_bytes)(&result).ok_or(RegistryBrowserError::InvalidRequest)?
        > MAX_REGISTRY_PAGE_BYTES
    {
        return Err(RegistryBrowserError::TooLarge);
    }
    if let Some(id) = &result.next_cursor {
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
    }
    Ok(result)
}

fn hive_entries(
    conn: &(impl persistence_source::SourceReadAccess + ?Sized),
    source: &DataSourceId,
) -> Result<Vec<domain::FileEntry>, RegistryBrowserError> {
    let artifacts = ArtifactRepo::new(conn)
        .list_by_family(Some("RegistryHive"))
        .map_err(|_| RegistryBrowserError::SourceUnavailable)?;
    let repo = FileRepo::new(conn);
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
