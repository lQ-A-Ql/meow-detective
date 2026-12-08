use super::{
    mapping, session::with_session, RegistryBrowserContext, RegistryBrowserError,
    RegistryBrowserRegistry,
};
use domain::registry_browser::*;

pub fn resolve_key(
    registry: &RegistryBrowserRegistry,
    ctx: &RegistryBrowserContext<'_>,
    request: RegistryKeyResolveRequest,
) -> Result<RegistryKeyMetadata, RegistryBrowserError> {
    with_session(registry, ctx, &request.session_id, |s| {
        let key = s.hive.resolve(&request.key_path)?;
        let id = s.issue_key(key.clone())?;
        Ok(mapping::key(&key, id))
    })
}

pub fn list_subkeys(
    registry: &RegistryBrowserRegistry,
    ctx: &RegistryBrowserContext<'_>,
    request: RegistrySubkeysRequest,
    sizing: RegistryPageSizing,
) -> Result<RegistrySubkeyPage, RegistryBrowserError> {
    let limit = mapping::page_limit(request.limit)?;
    with_session(registry, ctx, &request.session_id, |s| {
        let key = s.key(&request.key_id)?;
        let scope = format!("keys:{}", request.key_id);
        let start = s.start(request.cursor.as_deref(), &scope)?;
        let page = s.hive.subkeys(&key, start, limit)?;
        let item_count = page.items.len();
        let mut result = RegistrySubkeyPage {
            coverage: mapping::coverage(page.declared.into(), 0, 0, false),
            keys: Vec::new(),
            diagnostics: mapping::list_diagnostics(page.diagnostic),
            next_cursor: None,
        };
        let mut bytes = result.diagnostics.iter().map(sizing.diagnostic_bytes).sum();
        let mut next = page.next;
        for (index, (offset, item)) in page.items.into_iter().enumerate() {
            let diagnostics = result.diagnostics.len();
            let key = match item {
                Ok(key) => {
                    let id = s.issue_key(key.clone())?;
                    mapping::key(&key, id)
                }
                Err(_) => {
                    let id = format!("corrupt-{offset}");
                    result
                        .diagnostics
                        .push(mapping::diagnostic("corruptKey", Some(id.clone())));
                    mapping::corrupt_key(offset, id)
                }
            };
            let candidate = bytes
                + (sizing.key_bytes)(&key)
                + result.diagnostics[diagnostics..]
                    .iter()
                    .map(sizing.diagnostic_bytes)
                    .sum::<usize>();
            result.coverage = mapping::coverage(
                page.declared.into(),
                index + 1,
                if index + 1 == item_count {
                    page.skipped
                } else {
                    0
                },
                !result.diagnostics.is_empty(),
            );
            result.next_cursor = (index + 1 < item_count || page.next.is_some())
                .then(|| uuid::Uuid::nil().to_string());
            if (sizing.keys_response_bytes)(&result, candidate) > MAX_REGISTRY_PAGE_BYTES {
                result.diagnostics.truncate(diagnostics);
                if result.keys.is_empty() {
                    return Err(RegistryBrowserError::TooLarge);
                }
                next = Some(start + index);
                break;
            }
            bytes = candidate;
            result.keys.push(key);
        }
        result.coverage = mapping::coverage(
            page.declared.into(),
            result.keys.len(),
            if result.keys.len() == item_count {
                page.skipped
            } else {
                0
            },
            !result.diagnostics.is_empty(),
        );
        result.next_cursor = s.cursor(next, scope)?;
        if (sizing.keys_response_bytes)(&result, bytes) > MAX_REGISTRY_PAGE_BYTES {
            return Err(RegistryBrowserError::TooLarge);
        }
        Ok(result)
    })
}
pub fn list_values(
    registry: &RegistryBrowserRegistry,
    ctx: &RegistryBrowserContext<'_>,
    request: RegistryValuesRequest,
    sizing: RegistryPageSizing,
) -> Result<RegistryValuePage, RegistryBrowserError> {
    let limit = mapping::page_limit(request.limit)?;
    with_session(registry, ctx, &request.session_id, |s| {
        let key = s.key(&request.key_id)?;
        let scope = format!("values:{}", request.key_id);
        let start = s.start(request.cursor.as_deref(), &scope)?;
        let page = s.hive.values(&key, start, limit)?;
        let item_count = page.items.len();
        let mut result = RegistryValuePage {
            coverage: mapping::coverage(page.declared.into(), 0, 0, false),
            values: Vec::new(),
            diagnostics: mapping::list_diagnostics(page.diagnostic),
            next_cursor: None,
        };
        let mut bytes = result.diagnostics.iter().map(sizing.diagnostic_bytes).sum();
        let mut next = page.next;
        for (index, (offset, item)) in page.items.into_iter().enumerate() {
            let diagnostics = result.diagnostics.len();
            let value = match item {
                Ok(value) => {
                    let id = s.issue_value(key.offset, offset)?;
                    if value.data_error.is_some() {
                        result
                            .diagnostics
                            .push(mapping::diagnostic("corruptValue", Some(id.clone())));
                    }
                    mapping::value(value, id)
                }
                Err(_) => {
                    let id = format!("corrupt-{offset}");
                    result
                        .diagnostics
                        .push(mapping::diagnostic("corruptValue", Some(id.clone())));
                    mapping::corrupt_value(offset, id)
                }
            };
            let candidate = bytes
                + (sizing.value_bytes)(&value)
                + result.diagnostics[diagnostics..]
                    .iter()
                    .map(sizing.diagnostic_bytes)
                    .sum::<usize>();
            result.coverage = mapping::coverage(
                page.declared.into(),
                index + 1,
                if index + 1 == item_count {
                    page.skipped
                } else {
                    0
                },
                !result.diagnostics.is_empty(),
            );
            result.next_cursor = (index + 1 < item_count || page.next.is_some())
                .then(|| uuid::Uuid::nil().to_string());
            if (sizing.values_response_bytes)(&result, candidate) > MAX_REGISTRY_PAGE_BYTES {
                result.diagnostics.truncate(diagnostics);
                if result.values.is_empty() {
                    return Err(RegistryBrowserError::TooLarge);
                }
                next = Some(start + index);
                break;
            }
            bytes = candidate;
            result.values.push(value);
        }
        result.coverage = mapping::coverage(
            page.declared.into(),
            result.values.len(),
            if result.values.len() == item_count {
                page.skipped
            } else {
                0
            },
            !result.diagnostics.is_empty(),
        );
        result.next_cursor = s.cursor(next, scope)?;
        if (sizing.values_response_bytes)(&result, bytes) > MAX_REGISTRY_PAGE_BYTES {
            return Err(RegistryBrowserError::TooLarge);
        }
        Ok(result)
    })
}
pub fn read_value_range(
    registry: &RegistryBrowserRegistry,
    ctx: &RegistryBrowserContext<'_>,
    request: RegistryValueRangeRequest,
) -> Result<RegistryValueRange, RegistryBrowserError> {
    with_session(registry, ctx, &request.session_id, |s| {
        let key = s.key(&request.key_id)?;
        let (parent, offset) = s
            .values
            .get(&request.value_id)
            .copied()
            .ok_or(RegistryBrowserError::InvalidRequest)?;
        if parent != key.offset {
            return Err(RegistryBrowserError::InvalidRequest);
        }
        let value = s.hive.value_metadata(offset)?;
        let range = s
            .hive
            .value_range(&value, request.offset, request.length as usize)?;
        let eof = request.offset + range.bytes.len() as u64 >= range.total_length as u64;
        let decode_status = if range.partial {
            RegistryValueDecodeStatus::Partial
        } else if range.decoded.is_some() {
            RegistryValueDecodeStatus::Decoded
        } else {
            RegistryValueDecodeStatus::RawOnly
        };
        Ok(RegistryValueRange {
            value_id: request.value_id,
            offset: request.offset,
            total_length: range.total_length as u64,
            bytes: range.bytes,
            eof,
            decode_status,
            diagnostics: Vec::new(),
            decoded_text: range.decoded,
            overlay_source: match range.overlay_source {
                artifacts_windows::registry::browser::BrowserOverlaySource::Base => {
                    RegistryOverlaySource::Base
                }
                artifacts_windows::registry::browser::BrowserOverlaySource::Recovered => {
                    RegistryOverlaySource::Recovered
                }
                artifacts_windows::registry::browser::BrowserOverlaySource::Merged => {
                    RegistryOverlaySource::Merged
                }
            },
        })
    })
}
