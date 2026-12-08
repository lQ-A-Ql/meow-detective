use super::{
    session::with_session, RegistryBrowserContext, RegistryBrowserError, RegistryBrowserRegistry,
};
use domain::registry_browser::{
    RegistryOverlaySource, RegistryPageSizing, RegistrySearchHit, RegistrySearchPage,
    RegistrySearchRequest, MAX_REGISTRY_PAGE_BYTES,
};

pub fn search_hive(
    registry: &RegistryBrowserRegistry,
    ctx: &RegistryBrowserContext<'_>,
    request: RegistrySearchRequest,
    sizing: RegistryPageSizing,
) -> Result<RegistrySearchPage, RegistryBrowserError> {
    search_hive_with_cancel(
        registry,
        ctx,
        request,
        &std::sync::atomic::AtomicBool::new(false),
        &|_, _| {},
        sizing,
    )
}

pub fn search_hive_with_cancel(
    registry: &RegistryBrowserRegistry,
    ctx: &RegistryBrowserContext<'_>,
    request: RegistrySearchRequest,
    cancel: &std::sync::atomic::AtomicBool,
    progress: &(dyn Fn(u64, u64) + Sync),
    sizing: RegistryPageSizing,
) -> Result<RegistrySearchPage, RegistryBrowserError> {
    let snapshot = with_session(registry, ctx, &request.session_id, |session| {
        Ok(session.hive.clone())
    })?;
    let page = snapshot.search_with_cancel(&request.query, cancel, progress)?;
    with_session(registry, ctx, &request.session_id, |_| Ok(()))?;
    let result = RegistrySearchPage {
        hits: page
            .hits
            .into_iter()
            .map(|hit| RegistrySearchHit {
                kind: hit.kind.into(),
                path: hit.path,
                name: hit.name,
                cell_offset: hit.cell_offset,
                matched_field: hit.matched_field.into(),
                preview: hit.preview,
                key_cell_offset: hit.key_offset,
                value_index: hit.value_index,
                data_offset: hit.data_offset,
                overlay_source: search_overlay(hit.overlay_source),
                data_overlay_source: search_overlay(hit.data_overlay_source),
            })
            .collect(),
        scanned_keys: page.scanned_keys,
        scanned_values: page.scanned_values,
        skipped_count: page.skipped,
        truncated: page.truncated,
        total_matches: page.total_matches,
        complete: page.complete,
    };
    let bytes = result.hits.iter().map(sizing.hit_bytes).sum();
    if (sizing.search_response_bytes)(&result, bytes) > MAX_REGISTRY_PAGE_BYTES {
        return Err(RegistryBrowserError::TooLarge);
    }
    Ok(result)
}

fn search_overlay(
    source: artifacts_windows::registry::browser::BrowserOverlaySource,
) -> RegistryOverlaySource {
    match source {
        artifacts_windows::registry::browser::BrowserOverlaySource::Base => {
            RegistryOverlaySource::Base
        }
        artifacts_windows::registry::browser::BrowserOverlaySource::Recovered => {
            RegistryOverlaySource::Recovered
        }
        artifacts_windows::registry::browser::BrowserOverlaySource::Merged => {
            RegistryOverlaySource::Merged
        }
    }
}
