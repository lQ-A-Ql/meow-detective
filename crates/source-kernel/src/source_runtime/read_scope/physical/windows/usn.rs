use std::{fs::File, io, mem::offset_of, os::windows::io::AsRawHandle};

use windows_sys::Win32::{
    Foundation::{
        ERROR_INVALID_FUNCTION, ERROR_JOURNAL_DELETE_IN_PROGRESS, ERROR_JOURNAL_NOT_ACTIVE,
        ERROR_NOT_SUPPORTED,
    },
    Storage::FileSystem::FILE_ID_INFO,
    System::{
        Ioctl::{FSCTL_READ_FILE_USN_DATA, READ_FILE_USN_DATA, USN_RECORD_V2, USN_RECORD_V3},
        IO::DeviceIoControl,
    },
};

const MAX_RECORD_BYTES: usize = 2048;

// The last journaled sequence distinguishes completed writes from clock-stamp
// collisions. It is not a journal-incarnation or active-writer attestation.
pub(super) fn read(file: &File, expected: &FILE_ID_INFO) -> io::Result<Option<i64>> {
    let input = READ_FILE_USN_DATA {
        MinMajorVersion: 2,
        MaxMajorVersion: 3,
    };
    let mut output = [0u8; MAX_RECORD_BYTES];
    let mut returned = 0;
    // SAFETY: the input has the native size, output is initialized and bounded,
    // and the synchronous file handle stays live for the entire query.
    let ok = unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            FSCTL_READ_FILE_USN_DATA,
            (&input as *const READ_FILE_USN_DATA).cast(),
            std::mem::size_of_val(&input) as u32,
            output.as_mut_ptr().cast(),
            output.len() as u32,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return classify_query_error(io::Error::last_os_error());
    }
    let record = output
        .get(..returned as usize)
        .ok_or_else(|| invalid("native USN query exceeded its output buffer"))?;
    parse(record, &expected.FileId.Identifier)
}

fn classify_query_error(error: io::Error) -> io::Result<Option<i64>> {
    match error.raw_os_error().map(|code| code as u32) {
        Some(
            ERROR_INVALID_FUNCTION
            | ERROR_NOT_SUPPORTED
            | ERROR_JOURNAL_NOT_ACTIVE
            | ERROR_JOURNAL_DELETE_IN_PROGRESS,
        ) => Ok(None),
        _ => Err(error),
    }
}

fn parse(record: &[u8], expected_id: &[u8; 16]) -> io::Result<Option<i64>> {
    let length = u32::from_le_bytes(bytes(record, 0)?) as usize;
    let major = u16::from_le_bytes(bytes(record, 4)?);
    let minor = u16::from_le_bytes(bytes(record, 6)?);
    if length != record.len() || length > MAX_RECORD_BYTES || !length.is_multiple_of(8) {
        return Err(invalid("native USN record has an invalid length"));
    }
    if minor != 0 {
        return Err(unsupported(
            "native USN record minor version is unsupported",
        ));
    }
    let (fixed, id_length, usn_offset, name_length_offset, name_offset_offset) = match major {
        2 => (
            offset_of!(USN_RECORD_V2, FileName),
            8,
            offset_of!(USN_RECORD_V2, Usn),
            offset_of!(USN_RECORD_V2, FileNameLength),
            offset_of!(USN_RECORD_V2, FileNameOffset),
        ),
        3 => (
            offset_of!(USN_RECORD_V3, FileName),
            16,
            offset_of!(USN_RECORD_V3, Usn),
            offset_of!(USN_RECORD_V3, FileNameLength),
            offset_of!(USN_RECORD_V3, FileNameOffset),
        ),
        _ => {
            return Err(unsupported(
                "native USN record major version is unsupported",
            ))
        }
    };
    if length < fixed {
        return Err(invalid("native USN record is truncated"));
    }
    let mut actual_id = [0u8; 16];
    actual_id[..id_length].copy_from_slice(
        record
            .get(8..8 + id_length)
            .ok_or_else(|| invalid("native USN file ID is truncated"))?,
    );
    if &actual_id != expected_id {
        return Err(invalid("native USN record belongs to a different file"));
    }
    let name_length = u16::from_le_bytes(bytes(record, name_length_offset)?) as usize;
    let name_offset = u16::from_le_bytes(bytes(record, name_offset_offset)?) as usize;
    if !name_length.is_multiple_of(2)
        || !name_offset.is_multiple_of(2)
        || name_offset < fixed
        || name_offset
            .checked_add(name_length)
            .is_none_or(|end| end > length)
    {
        return Err(invalid("native USN filename range is invalid"));
    }
    validate_sequence(i64::from_le_bytes(bytes(record, usn_offset)?))
}

fn validate_sequence(usn: i64) -> io::Result<Option<i64>> {
    if usn < 0 {
        return Err(invalid("native USN sequence is negative"));
    }
    Ok((usn != 0).then_some(usn))
}

fn bytes<const N: usize>(record: &[u8], offset: usize) -> io::Result<[u8; N]> {
    record
        .get(offset..offset.saturating_add(N))
        .and_then(|value| value.try_into().ok())
        .ok_or_else(|| invalid("native USN record is truncated"))
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn unsupported(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, message)
}

#[cfg(test)]
#[path = "../../../../../tests/unit/physical_scope_windows_usn.rs"]
mod tests;
