use domain::hex_search::{HexSearchMode, HexSearchPhase, HexSearchRequest};
use domain::hex_search::{
    DEFAULT_HEX_SEARCH_MAX_MATCHES, MAX_ASCII_SEARCH_PATTERN_BYTES, MAX_HEX_SEARCH_MATCHES,
    MAX_HEX_SEARCH_PATTERN_BYTES,
};

fn hex_request(pattern: &str) -> HexSearchRequest {
    HexSearchRequest {
        file_ref: reference(),
        mode: HexSearchMode::Hex,
        pattern: pattern.to_string(),
        max_matches: None,
    }
}

fn ascii_request(pattern: &str) -> HexSearchRequest {
    HexSearchRequest {
        file_ref: reference(),
        mode: HexSearchMode::Ascii,
        pattern: pattern.to_string(),
        max_matches: None,
    }
}

fn reference() -> domain::evidence_lineage::EvidenceRef {
    domain::evidence_lineage::EvidenceRef::file(
        domain::evidence_lineage::GenerationRef::new(
            domain::structure::SourceRevisionRef {
                case_id: "case".into(),
                source_id: "source".into(),
                revision: 1,
            },
            "catalog",
        )
        .unwrap(),
        domain::FileEntryId("file".into()),
    )
    .unwrap()
}

#[test]
fn hex_pattern_accepts_whitespace_commas_and_0x_prefixes() {
    let bytes = hex_request(" 0x41, 0x42 0x43 ")
        .normalized_pattern()
        .expect("pattern must normalize");
    assert_eq!(bytes, vec![0x41, 0x42, 0x43]);

    let compact = hex_request("0x4142 43")
        .normalized_pattern()
        .expect("compact 0x pattern must normalize");
    assert_eq!(compact, vec![0x41, 0x42, 0x43]);
}

#[test]
fn hex_pattern_rejects_odd_length_and_invalid_characters() {
    assert!(hex_request("414").normalized_pattern().is_err());
    assert!(hex_request("41zz").normalized_pattern().is_err());
    assert!(hex_request("0x").normalized_pattern().is_err());
    assert!(hex_request("   ").normalized_pattern().is_err());
}

#[test]
fn hex_pattern_enforces_byte_bounds() {
    let one = "41";
    let max = "41".repeat(MAX_HEX_SEARCH_PATTERN_BYTES);
    let over = "41".repeat(MAX_HEX_SEARCH_PATTERN_BYTES + 1);

    assert_eq!(hex_request(one).normalized_pattern().unwrap().len(), 1);
    assert_eq!(
        hex_request(&max).normalized_pattern().unwrap().len(),
        MAX_HEX_SEARCH_PATTERN_BYTES
    );
    assert!(hex_request(&over).normalized_pattern().is_err());
}

#[test]
fn ascii_pattern_is_utf8_and_bounded() {
    let bytes = ascii_request("告警").normalized_pattern().unwrap();
    assert_eq!(bytes, "告警".as_bytes());

    assert!(ascii_request("").normalized_pattern().is_err());
    assert!(
        ascii_request(&"a".repeat(MAX_ASCII_SEARCH_PATTERN_BYTES + 1))
            .normalized_pattern()
            .is_err()
    );
}

#[test]
fn max_matches_defaults_and_clamps() {
    let mut request = hex_request("41");
    assert_eq!(
        request.max_matches(),
        DEFAULT_HEX_SEARCH_MAX_MATCHES as usize
    );

    request.max_matches = Some(0);
    assert_eq!(request.max_matches(), 1);
    request.max_matches = Some(u32::MAX);
    assert_eq!(request.max_matches(), MAX_HEX_SEARCH_MATCHES as usize);
}

#[test]
fn phase_terminality_matches_contract() {
    assert!(!HexSearchPhase::Queued.is_terminal());
    assert!(!HexSearchPhase::Running.is_terminal());
    assert!(!HexSearchPhase::Cancelling.is_terminal());
    assert!(HexSearchPhase::Completed.is_terminal());
    assert!(HexSearchPhase::Cancelled.is_terminal());
    assert!(HexSearchPhase::Failed.is_terminal());
}
