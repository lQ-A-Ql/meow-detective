use super::*;

fn record(major: u16, expected_id: [u8; 16], sequence: i64) -> Vec<u8> {
    let (fixed, usn_offset, name_length_offset, name_offset_offset) = match major {
        2 => (
            offset_of!(USN_RECORD_V2, FileName),
            offset_of!(USN_RECORD_V2, Usn),
            offset_of!(USN_RECORD_V2, FileNameLength),
            offset_of!(USN_RECORD_V2, FileNameOffset),
        ),
        3 => (
            offset_of!(USN_RECORD_V3, FileName),
            offset_of!(USN_RECORD_V3, Usn),
            offset_of!(USN_RECORD_V3, FileNameLength),
            offset_of!(USN_RECORD_V3, FileNameOffset),
        ),
        _ => panic!("test requires a supported USN version"),
    };
    let length = (fixed + 2).next_multiple_of(8);
    let mut bytes = vec![0u8; length];
    bytes[..4].copy_from_slice(&(length as u32).to_le_bytes());
    bytes[4..6].copy_from_slice(&major.to_le_bytes());
    let id_length = if major == 2 { 8 } else { 16 };
    bytes[8..8 + id_length].copy_from_slice(&expected_id[..id_length]);
    bytes[usn_offset..usn_offset + 8].copy_from_slice(&sequence.to_le_bytes());
    bytes[name_length_offset..name_length_offset + 2].copy_from_slice(&2u16.to_le_bytes());
    bytes[name_offset_offset..name_offset_offset + 2]
        .copy_from_slice(&(fixed as u16).to_le_bytes());
    bytes[fixed..fixed + 2].copy_from_slice(&(b'a' as u16).to_le_bytes());
    bytes
}

#[test]
fn native_usn_parser_accepts_v2_and_v3_without_reading_content() {
    let mut id = [0u8; 16];
    id[..8].copy_from_slice(&0x0012_3456_789a_bcdeu64.to_le_bytes());
    assert_eq!(parse(&record(2, id, 123), &id).unwrap(), Some(123));
    assert_eq!(parse(&record(3, id, 456), &id).unwrap(), Some(456));
    id[15] = 0x7a;
    assert_eq!(parse(&record(3, id, 789), &id).unwrap(), Some(789));
    assert_eq!(
        parse(&record(2, id, 789), &id).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
}

#[test]
fn native_usn_parser_rejects_unsupported_versions_and_negative_sequences() {
    let id = [0u8; 16];
    for major in [0, 1, 4, u16::MAX] {
        let mut bytes = record(3, id, 7);
        bytes[4..6].copy_from_slice(&major.to_le_bytes());
        assert_eq!(
            parse(&bytes, &id).unwrap_err().kind(),
            io::ErrorKind::Unsupported
        );
    }
    let mut minor = record(3, id, 7);
    minor[6..8].copy_from_slice(&1u16.to_le_bytes());
    assert_eq!(
        parse(&minor, &id).unwrap_err().kind(),
        io::ErrorKind::Unsupported
    );
    assert_eq!(
        parse(&record(3, id, -1), &id).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
}

#[test]
fn native_usn_downgrades_only_valid_zero_or_confirmed_unavailable_status() {
    use windows_sys::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, ERROR_IO_DEVICE, ERROR_SHARING_VIOLATION,
    };

    let id = [0u8; 16];
    for version in [2, 3] {
        let zero = record(version, id, 0);
        assert_eq!(parse(&zero, &id).unwrap(), None);
        assert_eq!(
            parse(&zero, &[1; 16]).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }
    for code in [
        ERROR_INVALID_FUNCTION,
        ERROR_NOT_SUPPORTED,
        ERROR_JOURNAL_NOT_ACTIVE,
        ERROR_JOURNAL_DELETE_IN_PROGRESS,
    ] {
        assert_eq!(
            classify_query_error(io::Error::from_raw_os_error(code as i32)).unwrap(),
            None
        );
    }
    for code in [
        ERROR_ACCESS_DENIED,
        ERROR_INVALID_PARAMETER,
        ERROR_IO_DEVICE,
        ERROR_SHARING_VIOLATION,
    ] {
        let error = classify_query_error(io::Error::from_raw_os_error(code as i32)).unwrap_err();
        assert_eq!(error.raw_os_error(), Some(code as i32));
    }
}

#[test]
fn native_usn_parser_rejects_truncation_bounds_and_file_identity_mismatch() {
    let id = [0u8; 16];
    let valid = record(3, id, 17);
    for end in 0..valid.len() {
        assert_eq!(
            parse(&valid[..end], &id).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }
    for length in [
        0,
        8,
        valid.len() as u32 - 1,
        valid.len() as u32 + 8,
        u32::MAX,
    ] {
        let mut bytes = valid.clone();
        bytes[..4].copy_from_slice(&length.to_le_bytes());
        assert_eq!(
            parse(&bytes, &id).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }
    let mut other_id = id;
    other_id[0] = 1;
    assert_eq!(
        parse(&valid, &other_id).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
}

#[test]
fn native_usn_parser_rejects_invalid_utf16_filename_ranges() {
    let id = [0u8; 16];
    for major in [2, 3] {
        let valid = record(major, id, 19);
        let (length_offset, offset_offset) = if major == 2 {
            (
                offset_of!(USN_RECORD_V2, FileNameLength),
                offset_of!(USN_RECORD_V2, FileNameOffset),
            )
        } else {
            (
                offset_of!(USN_RECORD_V3, FileNameLength),
                offset_of!(USN_RECORD_V3, FileNameOffset),
            )
        };
        for (offset, length) in [
            (0u16, 2u16),
            (1, 2),
            (valid.len() as u16, 2),
            (60, 1),
            (u16::MAX - 1, 4),
        ] {
            let mut bytes = valid.clone();
            bytes[length_offset..length_offset + 2].copy_from_slice(&length.to_le_bytes());
            bytes[offset_offset..offset_offset + 2].copy_from_slice(&offset.to_le_bytes());
            assert_eq!(
                parse(&bytes, &id).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
        }
    }
}
