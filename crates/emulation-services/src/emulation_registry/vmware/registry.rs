use std::path::PathBuf;

/// Fallback discovery for machines where VMware Workstation or Player is not
/// installed under the default Program Files layout. Workstation is probed
/// before Player by the caller.
pub(super) fn install_path(product: &str) -> Option<PathBuf> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};

    let subkey: Vec<u16> = format!(r"SOFTWARE\VMware, Inc.\{product}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let value: Vec<u16> = "InstallPath"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut byte_len = 0u32;
    // SAFETY: all pointers reference valid NUL-terminated UTF-16 strings or
    // caller-owned buffers that outlive both calls; the first call sizes the
    // buffer and the second fills it.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            subkey.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut byte_len,
        )
    };
    if status != ERROR_SUCCESS || byte_len == 0 {
        return None;
    }
    let mut buffer = vec![0u16; (byte_len as usize).div_ceil(2)];
    // SAFETY: `buffer` is sized from the first call and remains writable for
    // the duration of this call.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            subkey.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut byte_len,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let end = buffer
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(buffer.len());
    let path = PathBuf::from(String::from_utf16_lossy(&buffer[..end]));
    path.is_dir().then_some(path)
}
