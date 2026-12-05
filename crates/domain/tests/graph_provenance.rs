use domain::graph::{GraphProvenance, GraphProvenanceError, GraphProvenanceKind};

#[test]
fn current_provenance_preserves_kind_and_actual_producer_fields() {
    for kind in [
        GraphProvenanceKind::CorrelationRule,
        GraphProvenanceKind::Timeline,
        GraphProvenanceKind::CaseCrossSourceEntity,
    ] {
        let record = GraphProvenance {
            source_parser: Some("parser-id".into()),
            parser_version: Some("parser-version".into()),
            ..GraphProvenance::new(kind)
        };
        assert_eq!(
            GraphProvenance::decode(&record.encode().unwrap()).unwrap(),
            record
        );
    }
}

#[test]
fn persisted_text_and_unversioned_json_preserve_missing_producer_fields() {
    for raw in [
        "timeline:FILE_MODIFIED",
        r#"{"kind":"correlation_rule","match_signals":null,"families":[]}"#,
        r#"{"source_parser":"registry","parser_version":"2"}"#,
    ] {
        let record = GraphProvenance::decode(raw).unwrap();
        assert!(record.source_rule_id.is_none());
        assert!(record.extraction_timestamp.is_none());
    }
}

#[test]
fn corrupt_json_invalid_fields_and_unknown_versions_return_errors() {
    for raw in [
        "{",
        "[]",
        "null",
        r#"{"source_parser":7}"#,
        r#"{"kind":"unknown"}"#,
        "unrecognized-text",
    ] {
        assert!(GraphProvenance::decode(raw).is_err(), "{raw}");
    }
    assert!(matches!(
        GraphProvenance::decode(r#"{"schema_version":2}"#),
        Err(GraphProvenanceError::UnsupportedVersion(2)),
    ));
    assert!(GraphProvenance::decode("timeline:").is_err());
}
