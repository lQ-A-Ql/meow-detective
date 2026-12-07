use domain::evidence_task as model;
use domain::registry_browser;

pub(super) fn registry_page(
    value: registry_browser::RegistrySearchPage,
) -> model::RegistrySearchPage {
    model::RegistrySearchPage {
        hits: value
            .hits
            .into_iter()
            .map(|hit| model::RegistrySearchHit {
                kind: hit.kind,
                path: hit.path,
                name: hit.name,
                cell_offset: hit.cell_offset,
                matched_field: hit.matched_field,
                preview: hit.preview,
                key_cell_offset: hit.key_cell_offset,
                value_index: hit.value_index,
                data_offset: hit.data_offset,
                overlay_source: overlay(hit.overlay_source),
                data_overlay_source: overlay(hit.data_overlay_source),
            })
            .collect(),
        scanned_keys: value.scanned_keys,
        scanned_values: value.scanned_values,
        skipped_count: value.skipped_count,
        truncated: value.truncated,
        total_matches: value.total_matches,
        complete: value.complete,
    }
}

fn overlay(value: registry_browser::RegistryOverlaySource) -> model::RegistryOverlaySource {
    match value {
        registry_browser::RegistryOverlaySource::Base => model::RegistryOverlaySource::Base,
        registry_browser::RegistryOverlaySource::Recovered => {
            model::RegistryOverlaySource::Recovered
        }
        registry_browser::RegistryOverlaySource::Merged => model::RegistryOverlaySource::Merged,
    }
}
