use domain::registry_browser::{self as model, RegistryPageSizing};
use prost::Message;

use crate::proto::meow::registry::browser::v1 as wire;

fn field_bytes(length: usize) -> usize {
    1 + prost::encoding::encoded_len_varint(length as u64) + length
}

pub fn sizing() -> RegistryPageSizing {
    RegistryPageSizing {
        hives_response_bytes: |page| {
            super::types::hive_page(page.clone())
                .ok()
                .map(|page| field_bytes(page.encoded_len()))
        },
        key_bytes: |value| field_bytes(super::types::key(value.clone()).encoded_len()),
        keys_response_bytes: |page, entries| {
            field_bytes(
                wire::KeyPage {
                    keys: Vec::new(),
                    coverage: Some(super::types::coverage(page.coverage.clone())),
                    diagnostics: Vec::new(),
                    next_cursor: page.next_cursor.clone(),
                }
                .encoded_len()
                    + entries,
            )
        },
        value_bytes: |value| field_bytes(super::types::value_metadata(value.clone()).encoded_len()),
        values_response_bytes: |page, entries| {
            field_bytes(
                wire::ValuePage {
                    values: Vec::new(),
                    coverage: Some(super::types::coverage(page.coverage.clone())),
                    diagnostics: Vec::new(),
                    next_cursor: page.next_cursor.clone(),
                }
                .encoded_len()
                    + entries,
            )
        },
        hit_bytes: |value| field_bytes(super::types::search_hit(value.clone()).encoded_len()),
        search_response_bytes: |page, entries| {
            field_bytes(
                wire::SearchPage {
                    hits: Vec::new(),
                    scanned_keys: page.scanned_keys,
                    scanned_values: page.scanned_values,
                    skipped_count: page.skipped_count,
                    truncated: page.truncated,
                    total_matches: page.total_matches,
                    complete: page.complete,
                }
                .encoded_len()
                    + entries,
            )
        },
        diagnostic_bytes: |value: &model::RegistryBrowserDiagnostic| {
            field_bytes(super::types::diagnostic(value.clone()).encoded_len())
        },
    }
}
