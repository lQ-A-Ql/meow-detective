//! Tests for the export-side panic containment helper.

use plugin_api::{
    error_response, guarded_extract, MeowExtractRequest, MeowExtractResponse, MeowStatus,
};
use std::ffi::CString;

fn ok_response() -> MeowExtractResponse {
    MeowExtractResponse {
        struct_size: size_of::<MeowExtractResponse>() as u32,
        status: MeowStatus::Ok,
        payload: std::ptr::null_mut(),
        payload_len: 0,
        error_message: std::ptr::null_mut(),
    }
}

fn request() -> MeowExtractRequest {
    MeowExtractRequest {
        struct_size: size_of::<MeowExtractRequest>() as u32,
        file_path: c"x.pf".as_ptr().cast(),
        file_id: c"ds:1:1".as_ptr().cast(),
        data: b"data".as_ptr(),
        data_len: 4,
        companions: std::ptr::null(),
        companion_count: 0,
    }
}

#[test]
fn guarded_extract_passes_through_ok() {
    let req = request();
    // SAFETY: req lives through the call and its buffers are static.
    let response = unsafe { guarded_extract(&req, |_| ok_response()) };
    assert_eq!(response.status, MeowStatus::Ok);
}

#[test]
fn guarded_extract_turns_panics_into_internal_error() {
    let req = request();
    // SAFETY: req lives through the call and its buffers are static.
    let response = unsafe { guarded_extract(&req, |_| panic!("boom")) };
    assert_eq!(response.status, MeowStatus::InternalError);
    assert!(!response.error_message.is_null());
    // SAFETY: error_response transferred this CString via into_raw and we own it once.
    let message = unsafe { CString::from_raw(response.error_message.cast()) };
    assert!(message.to_string_lossy().contains("panicked"));
}

#[test]
fn guarded_extract_rejects_null_requests() {
    // SAFETY: guarded_extract explicitly accepts and rejects null before dereferencing it.
    let response = unsafe { guarded_extract(std::ptr::null(), |_| ok_response()) };
    assert_eq!(response.status, MeowStatus::InternalError);
    assert!(!response.error_message.is_null());
    // SAFETY: error_response transferred this CString via into_raw and we own it once.
    let message = unsafe { CString::from_raw(response.error_message.cast()) };
    assert_eq!(message.to_bytes(), b"null extract request");
}

#[test]
fn error_response_carries_the_message() {
    let response = error_response(MeowStatus::ParseError, "bad magic");
    assert_eq!(response.status, MeowStatus::ParseError);
    assert!(!response.error_message.is_null());
    // SAFETY: error_response transferred this CString via into_raw and we own it once.
    let message = unsafe { CString::from_raw(response.error_message.cast()) };
    assert_eq!(message.to_string_lossy(), "bad magic");
}
