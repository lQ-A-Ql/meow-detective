use std::{path::Path, sync::Arc};

use dokan::MountFlags;
use evidence_emulation::CowDisk;
use widestring::U16CString;

use super::ExtentHandler;
use crate::{lifecycle, volume, DokanError, DokanMount};

pub fn start(
    disk: Arc<CowDisk>,
    session_root: &Path,
    mount_point: &Path,
) -> Result<DokanMount, DokanError> {
    lifecycle::initialize();
    if dokan::get_driver_version() == 0 {
        return Err(DokanError::Backend(
            "the Dokan 2.x driver is not installed on this machine; emulation mounts require it"
                .to_string(),
        ));
    }
    let point = validate_mount_directory(session_root, mount_point)?;
    lifecycle::start(
        "meow-detective-emulation-dokan",
        point,
        mount_flags(),
        move |publication| ExtentHandler { disk, publication },
    )
}

fn mount_flags() -> MountFlags {
    MountFlags::CURRENT_SESSION
}

fn validate_mount_directory(
    session_root: &Path,
    mount_point: &Path,
) -> Result<U16CString, DokanError> {
    let invalid = |error: std::io::Error| DokanError::InvalidMountPoint(error.to_string());
    let metadata = std::fs::symlink_metadata(mount_point).map_err(invalid)?;
    if !metadata.is_dir() || volume::is_reparse_point(&metadata) {
        return Err(DokanError::InvalidMountPoint(
            "mount point must be a regular directory".into(),
        ));
    }
    let root = session_root.canonicalize().map_err(invalid)?;
    let point = mount_point.canonicalize().map_err(invalid)?;
    if point.parent() != Some(root.as_path())
        || point.file_name().and_then(|v| v.to_str()) != Some("mount")
    {
        return Err(DokanError::InvalidMountPoint(
            "mount point must be the session-owned mount directory".into(),
        ));
    }
    if std::fs::read_dir(&point).map_err(invalid)?.next().is_some() {
        return Err(DokanError::InvalidMountPoint(
            "mount point must be empty".into(),
        ));
    }
    let encoded = U16CString::from_os_str(point.as_os_str())
        .map_err(|error| DokanError::InvalidMountPoint(format!("path encoding failed: {error}")))?;
    volume::ensure_ntfs(&encoded)?;
    Ok(encoded)
}

#[cfg(test)]
#[path = "../../tests/unit/extent_directory.rs"]
mod tests;
