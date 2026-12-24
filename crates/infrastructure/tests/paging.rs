use infrastructure::paging::{
    decode_opaque_cursor, encode_opaque_cursor, validate_opaque_cursor, validate_page_offset,
    CursorCodecError, OffsetLimitError, MAX_OPAQUE_CURSOR_LENGTH, MAX_PAGE_OFFSET,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct CursorFixture {
    source_id: String,
    consumed: u64,
}

#[test]
fn opaque_cursor_round_trips_url_safe_payload() {
    let payload = CursorFixture {
        source_id: "source-a".to_string(),
        consumed: 42,
    };

    let cursor = encode_opaque_cursor(&payload).unwrap();
    let decoded: CursorFixture = decode_opaque_cursor(&cursor).unwrap();

    assert_eq!(decoded, payload);
    assert!(cursor.starts_with("v2.eyJzb3VyY2VfaWQiOiJzb3VyY2UtYSIsImNvbnN1bWVkIjo0Mn0."));
    assert_eq!(cursor, encode_opaque_cursor(&payload).unwrap());
    assert!(cursor
        .chars()
        .all(|character| !matches!(character, '+' | '/' | '=')));
}

#[test]
fn opaque_cursor_rejects_tampering_and_oversized_input() {
    let mut cursor = encode_opaque_cursor(&CursorFixture {
        source_id: "source-a".to_string(),
        consumed: 1,
    })
    .unwrap()
    .into_bytes();
    let payload_index = cursor.iter().position(|byte| *byte == b'.').unwrap() + 1;
    cursor[payload_index] = if cursor[payload_index] == b'A' {
        b'B'
    } else {
        b'A'
    };
    let cursor = String::from_utf8(cursor).unwrap();

    assert_eq!(
        decode_opaque_cursor::<CursorFixture>(&cursor).unwrap_err(),
        CursorCodecError::IntegrityMismatch
    );
    assert_eq!(
        validate_opaque_cursor(&"x".repeat(MAX_OPAQUE_CURSOR_LENGTH + 1)).unwrap_err(),
        CursorCodecError::Oversized
    );
}

#[test]
fn opaque_cursor_preserves_unicode_and_full_width_counts() {
    let payload = CursorFixture {
        source_id: "来源-a".to_string(),
        consumed: u64::MAX,
    };
    let cursor = encode_opaque_cursor(&payload).unwrap();

    assert!(cursor.is_ascii());
    assert_eq!(
        decode_opaque_cursor::<CursorFixture>(&cursor).unwrap(),
        payload
    );
}

#[test]
fn opaque_cursor_rejects_invalid_format_encoding_and_payload() {
    for (cursor, expected) in [
        ("", CursorCodecError::Empty),
        (" v2.payload.digest", CursorCodecError::InvalidFormat),
        ("v2.payload.digest ", CursorCodecError::InvalidFormat),
        ("来源", CursorCodecError::InvalidFormat),
        (
            "v1.eyJzb3VyY2VfaWQiOiJzb3VyY2UtYSIsImNvbnN1bWVkIjo0Mn0.lSrJpMnclF_21cM_SDwUL45uBYlZv6uPv0jv1qupXak",
            CursorCodecError::InvalidFormat,
        ),
        ("v2.payload", CursorCodecError::InvalidFormat),
        ("v2.payload.digest.extra", CursorCodecError::InvalidFormat),
        ("v2.!.AAAA", CursorCodecError::InvalidEncoding),
        ("v2.e30.!", CursorCodecError::InvalidEncoding),
        ("v2.e30.AAAA", CursorCodecError::IntegrityMismatch),
    ] {
        assert_eq!(
            decode_opaque_cursor::<CursorFixture>(cursor).unwrap_err(),
            expected
        );
    }
    let cursor = encode_opaque_cursor(&serde_json::json!({
        "source_id": 42,
        "consumed": 1
    }))
    .unwrap();
    assert_eq!(
        decode_opaque_cursor::<CursorFixture>(&cursor).unwrap_err(),
        CursorCodecError::InvalidPayload
    );
}

#[test]
fn opaque_cursor_length_limit_includes_the_encoded_envelope() {
    assert_eq!(
        validate_opaque_cursor(&"a".repeat(MAX_OPAQUE_CURSOR_LENGTH)),
        Ok(())
    );
    assert_eq!(
        encode_opaque_cursor(&CursorFixture {
            source_id: "a".repeat(MAX_OPAQUE_CURSOR_LENGTH),
            consumed: 1,
        }),
        Err(CursorCodecError::Oversized)
    );
}

#[test]
fn item_offset_bounds_are_inclusive_and_report_typed_errors() {
    for offset in [0, 9_999, MAX_PAGE_OFFSET] {
        assert_eq!(validate_page_offset(offset), Ok(()));
    }
    for offset in [MAX_PAGE_OFFSET + 1, u64::MAX] {
        let error = validate_page_offset(offset).unwrap_err();
        assert_eq!(error, OffsetLimitError { offset });
        assert!(error.to_string().contains("nextCursor"));
        assert!(error.to_string().contains("10000"));
    }
}
