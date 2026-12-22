use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
use std::{
    collections::HashMap,
    fs::{File, OpenOptions},
    io,
    path::Path,
    sync::{Arc, LazyLock, Mutex, Weak},
};
mod usn;

use windows_sys::Win32::Storage::FileSystem::{
    FileBasicInfo, FileIdInfo, GetFileInformationByHandle, GetFileInformationByHandleEx,
    GetVolumeInformationByHandleW, BY_HANDLE_FILE_INFORMATION, FILE_BASIC_INFO,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_ID_INFO, FILE_SHARE_READ,
};

use super::ObservedIdentity;

pub(super) fn file_identity(path: &Path) -> io::Result<Vec<u8>> {
    file_observation(path).map(|(_, identity)| identity)
}

pub(super) fn file_observation(path: &Path) -> io::Result<(std::fs::Metadata, Vec<u8>)> {
    file_observation_with(path, usn::read)
}

fn file_observation_with(
    path: &Path,
    read_usn: impl FnOnce(&File, &FILE_ID_INFO) -> io::Result<Option<i64>>,
) -> io::Result<(std::fs::Metadata, Vec<u8>)> {
    let file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    observe_open_file(&file, read_usn)
}

fn observe_open_file(
    file: &File,
    read_usn: impl FnOnce(&File, &FILE_ID_INFO) -> io::Result<Option<i64>>,
) -> io::Result<(std::fs::Metadata, Vec<u8>)> {
    observe_with_mode(file, FileObservationMode::capture(file)?, read_usn)
}

#[derive(Clone, Copy)]
enum FileObservationMode {
    NativeChangeStamp,
    Locked,
}

impl FileObservationMode {
    fn capture(file: &File) -> io::Result<Self> {
        match filesystem(file)?.as_str() {
            "NTFS" | "ReFS" => Ok(Self::NativeChangeStamp),
            "exFAT" | "FAT" | "FAT32" => Ok(Self::Locked),
            _ => Err(unsupported_filesystem()),
        }
    }
}

fn observe_with_mode(
    file: &File,
    mode: FileObservationMode,
    read_usn: impl FnOnce(&File, &FILE_ID_INFO) -> io::Result<Option<i64>>,
) -> io::Result<(std::fs::Metadata, Vec<u8>)> {
    let identity = match mode {
        FileObservationMode::NativeChangeStamp => change_identity(file, read_usn)?.bytes,
        FileObservationMode::Locked => locked_identity(file)?,
    };
    Ok((file.metadata()?, identity))
}

/// An open read window owns its volume classification for the lifetime of the handle.
pub struct HeldPhysicalFile {
    file: File,
    mode: FileObservationMode,
}

impl HeldPhysicalFile {
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(path)?;
        let mode = FileObservationMode::capture(&file)?;
        Ok(Self { file, mode })
    }

    /// Re-observe current identity and metadata; only the volume type is cached.
    pub fn observe(&self) -> io::Result<(std::fs::Metadata, Vec<u8>)> {
        observe_with_mode(&self.file, self.mode, usn::read)
    }
}

pub(super) enum PhysicalFile {
    Native(File),
    Locked(Arc<LockedWindow>),
}

pub(super) struct LockedWindow {
    file: File,
    epoch: uuid::Uuid,
    identity: Vec<u8>,
}

static LOCKED_WINDOWS: LazyLock<Mutex<HashMap<Vec<u8>, Weak<LockedWindow>>>> =
    LazyLock::new(Mutex::default);

impl PhysicalFile {
    pub(super) fn as_file(&self) -> &File {
        match self {
            Self::Native(file) => file,
            Self::Locked(window) => &window.file,
        }
    }

    pub(super) fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        let filesystem = filesystem(&file)?;
        match filesystem.as_str() {
            "NTFS" | "ReFS" => Ok(Self::Native(file)),
            "exFAT" | "FAT" | "FAT32" => locked_window(path, &filesystem).map(Self::Locked),
            _ => Err(unsupported_filesystem()),
        }
    }

    pub(super) fn identity(&self) -> io::Result<Vec<u8>> {
        self.observe_identity().map(|identity| identity.bytes)
    }

    pub(super) fn observe_identity(&self) -> io::Result<ObservedIdentity> {
        match self {
            Self::Locked(window) => {
                let mut bytes = locked_identity(&window.file)?;
                bytes.extend_from_slice(window.epoch.as_bytes());
                Ok(ObservedIdentity {
                    bytes,
                    missing_host_usn: false,
                })
            }
            Self::Native(file) => change_identity(file, usn::read),
        }
    }
}

fn locked_window(path: &Path, expected_filesystem: &str) -> io::Result<Arc<LockedWindow>> {
    let file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)?;
    if filesystem(&file)? != expected_filesystem {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "backing filesystem changed during admission",
        ));
    }
    let identity = locked_identity(&file)?;
    let mut windows = LOCKED_WINDOWS
        .lock()
        .map_err(|_| io::Error::other("physical read windows lock poisoned"))?;
    if let Some(window) = windows.get(&identity).and_then(Weak::upgrade) {
        return Ok(window);
    }
    let window = Arc::new(LockedWindow {
        file,
        epoch: uuid::Uuid::new_v4(),
        identity: identity.clone(),
    });
    windows.insert(identity, Arc::downgrade(&window));
    Ok(window)
}

impl Drop for LockedWindow {
    fn drop(&mut self) {
        let mut windows = LOCKED_WINDOWS
            .lock()
            .expect("physical read windows lock poisoned");
        if windows
            .get(&self.identity)
            .is_some_and(|window| std::ptr::eq(window.as_ptr(), self))
        {
            windows.remove(&self.identity);
        }
    }
}

fn filesystem(file: &File) -> io::Result<String> {
    let mut name = [0u16; 32];
    // SAFETY: the live handle and writable UTF-16 buffer have the declared sizes.
    let ok = unsafe {
        GetVolumeInformationByHandleW(
            file.as_raw_handle(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            name.as_mut_ptr(),
            name.len() as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let count = name
        .iter()
        .position(|value| *value == 0)
        .ok_or_else(|| io::Error::other("unterminated filesystem name"))?;
    String::from_utf16(&name[..count]).map_err(io::Error::other)
}

fn locked_identity(file: &File) -> io::Result<Vec<u8>> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the initialized structure has the native size and the handle remains open.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut value = vec![1];
    for part in [
        info.dwVolumeSerialNumber,
        info.nFileIndexHigh,
        info.nFileIndexLow,
        info.nFileSizeHigh,
        info.nFileSizeLow,
        info.ftCreationTime.dwHighDateTime,
        info.ftCreationTime.dwLowDateTime,
        info.ftLastWriteTime.dwHighDateTime,
        info.ftLastWriteTime.dwLowDateTime,
    ] {
        value.extend_from_slice(&part.to_le_bytes());
    }
    Ok(value)
}

fn unsupported_filesystem() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "backing filesystem has no admitted read-scope identity",
    )
}

fn change_identity(
    file: &File,
    read_usn: impl FnOnce(&File, &FILE_ID_INFO) -> io::Result<Option<i64>>,
) -> io::Result<ObservedIdentity> {
    let mut basic = FILE_BASIC_INFO::default();
    let mut id = FILE_ID_INFO::default();
    // SAFETY: both buffers have exact native structure sizes and the file handle remains open.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileBasicInfo,
            (&mut basic as *mut FILE_BASIC_INFO).cast(),
            std::mem::size_of_val(&basic) as u32,
        ) != 0
            && GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileIdInfo,
                (&mut id as *mut FILE_ID_INFO).cast(),
                std::mem::size_of_val(&id) as u32,
            ) != 0
    };
    if !ok {
        return Err(io::Error::last_os_error());
    }
    let sequence = read_usn(file, &id)?;
    let mut value = vec![2];
    value.extend_from_slice(&id.VolumeSerialNumber.to_le_bytes());
    value.extend_from_slice(&id.FileId.Identifier);
    value.extend_from_slice(&basic.ChangeTime.to_le_bytes());
    value.extend_from_slice(&basic.LastWriteTime.to_le_bytes());
    value.extend_from_slice(&file.metadata()?.len().to_le_bytes());
    // Zero encodes an absent USN, not a wildcard. A previously bound nonzero
    // sequence cannot compare equal when USN support disappears or returns.
    value.extend_from_slice(&sequence.unwrap_or_default().to_le_bytes());
    Ok(ObservedIdentity {
        bytes: value,
        missing_host_usn: sequence.is_none(),
    })
}

#[cfg(test)]
#[path = "../../../../tests/unit/physical_scope_windows.rs"]
mod tests;
