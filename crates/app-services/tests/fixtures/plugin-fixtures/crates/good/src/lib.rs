//! Fixture plugin: the happy path. Returns a valid payload with one artifact,
//! one timeline event and one warning (plugin system M2 tests).

use plugin_api::{
    MeowEvidencePlatform, MeowExtractRequest, MeowExtractResponse, MeowPluginInfo, MeowStatus,
    MEOW_PLUGIN_ABI_VERSION,
};

const PAYLOAD: &[u8] = br#"{
  "artifacts": [
    {
      "family": "Fixture",
      "title": "fixture artifact",
      "summary": "ok",
      "confidence": 0.9,
      "attrs": { "origin": "plugin" }
    }
  ],
  "timelineEvents": [
    {
      "timestampUtc": "2026-08-01T12:00:00Z",
      "eventType": "Execution",
      "description": "fixture event",
      "attrs": {}
    }
  ],
  "warnings": ["fixture warning"]
}"#;

#[no_mangle]
pub unsafe extern "C" fn meow_plugin_info() -> MeowPluginInfo {
    MeowPluginInfo {
        struct_size: std::mem::size_of::<MeowPluginInfo>() as u32,
        abi_version: MEOW_PLUGIN_ABI_VERSION,
        plugin_id: b"meow.fixture.good\0".as_ptr(),
        plugin_version: b"0.1.0\0".as_ptr(),
        display_name: b"Fixture Good\0".as_ptr(),
        evidence_platform: MeowEvidencePlatform::Windows,
        families_json: b"[\"Fixture\"]\0".as_ptr(),
        path_patterns_json: b"[\"*.mfx\", \"fixture-exact.bin\"]\0".as_ptr(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn meow_plugin_extract(
    request: *const MeowExtractRequest,
) -> MeowExtractResponse {
    if request.is_null() {
        return error_response("null request");
    }
    // SAFETY: the host guarantees the request is valid for the call duration.
    let request = unsafe { &*request };
    // SAFETY: request buffers remain valid throughout this synchronous call.
    let data = if request.data_len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(request.data, request.data_len as usize) }
    };
    // SAFETY: the host supplies companion_count valid companion descriptors.
    let companions = if request.companion_count == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(request.companions, request.companion_count as usize) }
    };
    let companion_data = companions
        .iter()
        .map(|companion| {
            if companion.data_len == 0 {
                Vec::new()
            } else {
                // SAFETY: every companion buffer remains valid for the call.
                unsafe { std::slice::from_raw_parts(companion.data, companion.data_len as usize) }
                    .to_vec()
            }
        })
        .collect::<Vec<_>>();
    let mut payload: serde_json::Value = serde_json::from_slice(PAYLOAD).unwrap();
    let attrs = &mut payload["artifacts"][0]["attrs"];
    attrs["inputPointer"] = serde_json::json!(request.data as usize);
    attrs["inputBytes"] = serde_json::json!(data);
    attrs["companionBytes"] = serde_json::json!(companion_data);
    ok_response(&serde_json::to_vec(&payload).unwrap())
}

#[no_mangle]
pub unsafe extern "C" fn meow_plugin_free_buffer(ptr: *mut u8, len: u64) {
    if !ptr.is_null() && len > 0 {
        // SAFETY: ptr/len originate from this DLL's own response allocation.
        drop(unsafe { Vec::from_raw_parts(ptr, len as usize, len as usize) });
    }
}

fn ok_response(payload: &[u8]) -> MeowExtractResponse {
    let mut buffer = payload.to_vec();
    buffer.shrink_to_fit();
    let len = buffer.len() as u64;
    let ptr = buffer.as_mut_ptr();
    std::mem::forget(buffer);
    MeowExtractResponse {
        struct_size: std::mem::size_of::<MeowExtractResponse>() as u32,
        status: MeowStatus::Ok,
        payload: ptr,
        payload_len: len,
        error_message: std::ptr::null_mut(),
    }
}

fn error_response(message: &str) -> MeowExtractResponse {
    let mut buffer = message.as_bytes().to_vec();
    buffer.push(0);
    buffer.shrink_to_fit();
    let ptr = buffer.as_mut_ptr();
    std::mem::forget(buffer);
    MeowExtractResponse {
        struct_size: std::mem::size_of::<MeowExtractResponse>() as u32,
        status: MeowStatus::ParseError,
        payload: std::ptr::null_mut(),
        payload_len: 0,
        error_message: ptr,
    }
}
