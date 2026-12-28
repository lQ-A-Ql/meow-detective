#[cfg(feature = "extent")]
use std::os::windows::fs::MetadataExt;

#[cfg(feature = "extent")]
use widestring::U16CStr;
#[cfg(feature = "logical")]
use windows_sys::Win32::Storage::FileSystem::GetLogicalDrives;
#[cfg(feature = "extent")]
use windows_sys::Win32::Storage::FileSystem::{
    GetVolumeInformationW, GetVolumePathNameW, FILE_ATTRIBUTE_REPARSE_POINT,
};

use crate::DokanError;

#[cfg(feature = "extent")]
pub fn is_reparse_point(metadata: &std::fs::Metadata) -> bool {
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(feature = "logical")]
pub(crate) fn logical_drives() -> Result<u32, DokanError> {
    // SAFETY: GetLogicalDrives is a read-only query with no pointer arguments.
    let mask = unsafe { GetLogicalDrives() };
    if mask == 0 {
        return Err(DokanError::Backend(
            std::io::Error::last_os_error().to_string(),
        ));
    }
    Ok(mask)
}

#[cfg(feature = "extent")]
pub(crate) fn ensure_ntfs(path: &U16CStr) -> Result<(), DokanError> {
    let mut volume_path = [0u16; 261];
    // SAFETY: path is NUL-terminated and the API receives the full output buffer.
    let ok = unsafe {
        GetVolumePathNameW(
            path.as_ptr(),
            volume_path.as_mut_ptr(),
            volume_path.len() as u32,
        )
    };
    if ok == 0 {
        return Err(DokanError::InvalidMountPoint(
            std::io::Error::last_os_error().to_string(),
        ));
    }
    let mut filesystem_name = [0u16; 32];
    // SAFETY: GetVolumePathNameW populated the terminated volume path above.
    let ok = unsafe {
        GetVolumeInformationW(
            volume_path.as_ptr(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            filesystem_name.as_mut_ptr(),
            filesystem_name.len() as u32,
        )
    };
    if ok == 0 {
        return Err(DokanError::InvalidMountPoint(
            std::io::Error::last_os_error().to_string(),
        ));
    }
    let end = filesystem_name
        .iter()
        .position(|value| *value == 0)
        .unwrap_or(filesystem_name.len());
    if !String::from_utf16_lossy(&filesystem_name[..end]).eq_ignore_ascii_case("NTFS") {
        return Err(DokanError::InvalidMountPoint(
            "mount point must reside on an NTFS volume".into(),
        ));
    }
    Ok(())
}
