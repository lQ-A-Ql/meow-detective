use std::{
    collections::BTreeSet,
    ffi::OsString,
    fs::{File, OpenOptions},
    io,
    mem::{offset_of, size_of},
    os::windows::{ffi::OsStringExt, fs::OpenOptionsExt, io::AsRawHandle},
};

use windows_sys::Win32::{
    Foundation::{SetLastError, ERROR_MORE_DATA, ERROR_PATH_NOT_FOUND},
    Storage::FileSystem::{
        GetFileType, GetFinalPathNameByHandleW, GetVolumeNameForVolumeMountPointW,
        GetVolumePathNameW, FILE_NAME_OPENED, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        FILE_TYPE_DISK, FILE_TYPE_UNKNOWN, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, VOLUME_NAME_GUID,
    },
    System::Ioctl::{DISK_EXTENT, VOLUME_DISK_EXTENTS},
};

use super::ioctl::{invalid, query, unsupported};
use crate::resource_budget::{ResourceError, ResourceKind};

const PATH_UNITS: usize = 32_768;
const MAX_EXTENTS: usize = 128;

pub(super) fn open(file: &File) -> io::Result<Option<File>> {
    // SAFETY: this thread's error is cleared for the documented UNKNOWN result;
    // the borrowed File keeps the handle live for GetFileType.
    let file_type = unsafe {
        SetLastError(0);
        GetFileType(file.as_raw_handle())
    };
    if file_type == FILE_TYPE_UNKNOWN {
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(0) {
            return Err(error);
        }
    }
    if file_type != FILE_TYPE_DISK {
        return Ok(None);
    }
    let mut path = vec![0u16; PATH_UNITS];
    // SAFETY: the handle is live and the UTF-16 buffer has its declared capacity.
    let length = unsafe {
        GetFinalPathNameByHandleW(
            file.as_raw_handle(),
            path.as_mut_ptr(),
            path.len() as u32,
            FILE_NAME_OPENED | VOLUME_NAME_GUID,
        )
    };
    if length == 0 {
        let error = io::Error::last_os_error();
        return if error.raw_os_error() == Some(ERROR_PATH_NOT_FOUND as i32) || unsupported(&error) {
            Ok(None)
        } else {
            Err(error)
        };
    }
    if length as usize >= path.len() {
        return Err(invalid("storage query path exceeds the Windows path limit"));
    }
    let mut root = vec![0u16; PATH_UNITS];
    // SAFETY: both paths are NUL-terminated and root is a writable UTF-16 buffer.
    if unsafe { GetVolumePathNameW(path.as_ptr(), root.as_mut_ptr(), root.len() as u32) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut guid = [0u16; 64];
    // SAFETY: the mount point is NUL-terminated and guid has the declared capacity.
    if unsafe {
        GetVolumeNameForVolumeMountPointW(root.as_ptr(), guid.as_mut_ptr(), guid.len() as u32)
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let length = guid
        .iter()
        .position(|unit| *unit == 0)
        .ok_or_else(|| invalid("volume GUID is unterminated"))?;
    if length == 0 || guid[length - 1] != u16::from(b'\\') {
        return Err(invalid("volume GUID has no root terminator"));
    }
    open_device(&OsString::from_wide(&guid[..length - 1])).map(Some)
}

pub(super) fn open_device(path: &std::ffi::OsStr) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .access_mode(0)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .open(path)
}

pub(super) fn disk_numbers(volume: &File) -> io::Result<BTreeSet<u32>> {
    let bytes = offset_of!(VOLUME_DISK_EXTENTS, Extents) + MAX_EXTENTS * size_of::<DISK_EXTENT>();
    let mut buffer = vec![DISK_EXTENT::default(); bytes.div_ceil(size_of::<DISK_EXTENT>())];
    let outcome = query::<(), _>(
        volume,
        IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
        None,
        &mut buffer,
    );
    // SAFETY: native DISK_EXTENT storage has sufficient size and alignment for
    // VOLUME_DISK_EXTENTS; the entire buffer was initialized before the OS query.
    let count =
        unsafe { (*buffer.as_ptr().cast::<VOLUME_DISK_EXTENTS>()).NumberOfDiskExtents } as usize;
    if count > MAX_EXTENTS {
        return Err(ResourceError::Limit {
            resource: ResourceKind::Metadata,
            required: (offset_of!(VOLUME_DISK_EXTENTS, Extents) + count * size_of::<DISK_EXTENT>())
                as u64,
            limit: bytes as u64,
        }
        .into_io());
    }
    let returned = match outcome {
        Ok(returned) => returned,
        Err(error) if error.raw_os_error() == Some(ERROR_MORE_DATA as i32) => {
            return Err(invalid(
                "volume extent set changed during the storage query",
            ));
        }
        Err(error) => return Err(error),
    };
    let required = offset_of!(VOLUME_DISK_EXTENTS, Extents) + count * size_of::<DISK_EXTENT>();
    if count == 0 || returned < required {
        return Err(invalid(
            "volume extent query returned incomplete device bindings",
        ));
    }
    // SAFETY: required above validates every native extent within the initialized
    // output buffer; the pointer uses the Windows structure's declared offset.
    let extents = unsafe {
        std::slice::from_raw_parts(
            buffer
                .as_ptr()
                .cast::<u8>()
                .add(offset_of!(VOLUME_DISK_EXTENTS, Extents))
                .cast::<DISK_EXTENT>(),
            count,
        )
    };
    extents
        .iter()
        .map(|extent| {
            if extent.StartingOffset < 0 || extent.ExtentLength <= 0 {
                Err(invalid("volume extent has invalid native coordinates"))
            } else {
                Ok(extent.DiskNumber)
            }
        })
        .collect()
}
