use dokan::MountFlags;
use evidence_mount::MountSession;
use widestring::U16CString;

use super::ReadOnlyHandler;
use crate::{lifecycle, volume, DokanError, DokanMount};

pub fn start(
    session: MountSession,
    requested_mount_point: Option<&str>,
) -> Result<DokanMount, DokanError> {
    lifecycle::initialize();
    let point = match requested_mount_point {
        Some(value) => validate_drive_letter(value)?,
        None => find_free_drive_letter()?,
    };
    let point = U16CString::from_str(point)
        .map_err(|error| DokanError::InvalidMountPoint(error.to_string()))?;
    lifecycle::start(
        "meow-detective-dokan",
        point,
        mount_flags(),
        move |publication| ReadOnlyHandler {
            session,
            publication,
        },
    )
}

pub(super) fn mount_flags() -> MountFlags {
    MountFlags::WRITE_PROTECT | MountFlags::MOUNT_MANAGER
}

pub(super) fn validate_drive_letter(value: &str) -> Result<String, DokanError> {
    let letter = parse_drive_letter(value)?;
    let drives = volume::logical_drives()?;
    if drives & (1u32 << (letter - b'A')) != 0 || dokan_drive_is_mounted(letter) {
        return Err(DokanError::InvalidMountPoint(format!(
            "drive {}: is already in use",
            char::from(letter)
        )));
    }
    Ok(dokan_drive_mount_point(letter))
}

pub(super) fn parse_drive_letter(value: &str) -> Result<u8, DokanError> {
    let value = value.trim().trim_end_matches('\\');
    let bytes = value.as_bytes();
    if bytes.len() != 2 || bytes[1] != b':' || !bytes[0].is_ascii_alphabetic() {
        return Err(DokanError::InvalidMountPoint(
            "v1 accepts a drive letter such as M:".to_string(),
        ));
    }
    Ok(bytes[0].to_ascii_uppercase())
}

fn find_free_drive_letter() -> Result<String, DokanError> {
    let drives = volume::logical_drives()?;
    for letter in b'D'..=b'Z' {
        if drives & (1u32 << (letter - b'A')) == 0 && !dokan_drive_is_mounted(letter) {
            return Ok(dokan_drive_mount_point(letter));
        }
    }
    Err(DokanError::InvalidMountPoint(
        "no free drive letter is available".into(),
    ))
}

pub(super) fn dokan_drive_mount_point(letter: u8) -> String {
    format!("{}:\\", char::from(letter))
}

fn dokan_drive_is_mounted(letter: u8) -> bool {
    let suffix = format!("{}:", char::from(letter));
    dokan::list_mount_points(false).is_some_and(|mount_points| {
        mount_points.into_iter().any(|mount_point| {
            mount_point.mount_point.is_some_and(|value| {
                value
                    .to_string_lossy()
                    .to_ascii_uppercase()
                    .ends_with(&suffix)
            })
        })
    })
}
