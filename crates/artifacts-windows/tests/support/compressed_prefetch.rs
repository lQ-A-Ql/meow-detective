use chrono::{DateTime, Utc};
use testing::builders::build_prefetch_v30;
use windows_sys::Win32::Storage::Compression::{
    CloseCompressor, Compress, CreateCompressor, COMPRESSOR_HANDLE, COMPRESS_ALGORITHM_XPRESS_HUFF,
    COMPRESS_RAW,
};

struct CompressorGuard(COMPRESSOR_HANDLE);

impl Drop for CompressorGuard {
    fn drop(&mut self) {
        // SAFETY: this guard owns the handle returned by CreateCompressor.
        unsafe { CloseCompressor(self.0) };
    }
}

pub fn build_prefetch_mam_v30(
    exe_name: &str,
    run_count: u32,
    last_runs: &[DateTime<Utc>],
) -> Vec<u8> {
    let plain = build_prefetch_v30(exe_name, run_count, last_runs);
    let mut handle: COMPRESSOR_HANDLE = std::ptr::null_mut();
    // SAFETY: handle is a valid output pointer for the Windows compressor.
    let created = unsafe {
        CreateCompressor(
            COMPRESS_ALGORITHM_XPRESS_HUFF | COMPRESS_RAW,
            std::ptr::null(),
            &mut handle,
        )
    };
    assert_ne!(created, 0, "CreateCompressor should succeed on Windows");
    assert!(!handle.is_null(), "CreateCompressor returned null handle");
    let compressor = CompressorGuard(handle);
    let mut compressed = vec![0u8; plain.len() * 2 + 1024];
    let mut actual_size = 0usize;
    // SAFETY: both buffers remain live and their exact lengths are provided.
    let ok = unsafe {
        Compress(
            compressor.0,
            plain.as_ptr().cast(),
            plain.len(),
            compressed.as_mut_ptr().cast(),
            compressed.len(),
            &mut actual_size,
        )
    };
    assert_ne!(ok, 0, "Compress should succeed on Windows");
    compressed.truncate(actual_size);
    let mut data = Vec::with_capacity(8 + compressed.len());
    data.extend_from_slice(b"MAM\x04");
    data.extend_from_slice(&(plain.len() as u32).to_le_bytes());
    data.extend_from_slice(&compressed);
    data
}
