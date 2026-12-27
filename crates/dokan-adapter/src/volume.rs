use std::os::windows::fs::MetadataExt;

use widestring::U16CStr;
use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::{
    GetLogicalDrives, GetVolumeInformationW, GetVolumePathNameW, FILE_ATTRIBUTE_REPARSE_POINT,
};

use crate::DokanError;

pub fn is_reparse_point(metadata: &std::fs::Metadata) -> bool {
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
}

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

pub(crate) fn ensure_ntfs(path: &U16CStr) -> Result<(), DokanError> {
    let mut volume_path = [0u16; 261];
    // SAFETY: path is NUL-terminated and the API receives the full output buffer.
    unsafe { GetVolumePathNameW(PCWSTR(path.as_ptr()), &mut volume_path) }
        .map_err(|error| DokanError::InvalidMountPoint(error.to_string()))?;
    let mut filesystem_name = [0u16; 32];
    // SAFETY: GetVolumePathNameW populated the terminated volume path above.
    unsafe {
        GetVolumeInformationW(
            PCWSTR(volume_path.as_ptr()),
            None,
            None,
            None,
            None,
            Some(&mut filesystem_name),
        )
    }
    .map_err(|error| DokanError::InvalidMountPoint(error.to_string()))?;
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
