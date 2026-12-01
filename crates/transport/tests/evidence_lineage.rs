use serde_json::{json, Value};
use transport::dto::evidence_lineage::{
    EvidenceLineageEntryDto, EvidenceLineagePageDto, EvidenceLineageRequestDto,
};

fn request() -> Value {
    json!({
        "subjectJson": r#"{"kind":"source_revision","sourceRevision":{"caseId":"case","sourceId":"source","revision":18446744073709551615}}"#,
        "direction": "reverse",
        "relations": ["required_input"],
        "maxDepth": 8,
        "maxNodes": 32,
        "maxEdges": 64,
        "pageSize": 16,
        "pageBytes": 1048576,
        "includeExecution": true
    })
}

#[test]
fn request_round_trips_complete_reference_text_and_rejects_unknown_fields_and_budgets() {
    let wire = request();
    let request: EvidenceLineageRequestDto = serde_json::from_value(wire.clone()).unwrap();
    request.validate().unwrap();
    assert_eq!(serde_json::to_value(request).unwrap(), wire);
    for (field, value) in [
        ("sourcePath", json!("unauthorized")),
        ("maxDepth", json!(0)),
        ("maxNodes", json!(4097)),
        ("maxEdges", json!(16385)),
        ("pageSize", json!(257)),
        ("pageBytes", json!(4194305)),
        ("direction", json!("unknown")),
        ("subjectJson", json!("[]")),
        ("cursor", json!("")),
        ("relations", json!(["required_input", "required_input"])),
    ] {
        let mut invalid = wire.clone();
        invalid[field] = value;
        assert!(serde_json::from_value::<EvidenceLineageRequestDto>(invalid).is_err());
    }
}

#[test]
fn response_keeps_unsigned_values_as_decimal_or_json_text_without_rounding() {
    let wire = json!({
        "subjectJson": request()["subjectJson"],
        "manifestSha256": "a".repeat(64),
        "highWater": "9007199254740993",
        "nodesVisited": "1",
        "edgesVisited": "0",
        "entries": [{
            "kind": "node",
            "referenceJson": request()["subjectJson"],
            "depth": 0,
            "availabilityJson": r#"{"status":"available"}"#,
            "linked": true
        }],
        "stopReasons": []
    });
    let page: EvidenceLineagePageDto = serde_json::from_value(wire.clone()).unwrap();
    page.validate().unwrap();
    assert_eq!(serde_json::to_value(page).unwrap(), wire);
    for (field, value) in [
        ("highWater", json!(9007199254740993_u64)),
        ("nodesVisited", json!("01")),
        ("edgesVisited", json!("18446744073709551616")),
        ("manifestSha256", json!("A".repeat(64))),
        ("stopReasons", json!(["page_bytes", "page_bytes"])),
    ] {
        let mut invalid = wire.clone();
        invalid[field] = value;
        assert!(serde_json::from_value::<EvidenceLineagePageDto>(invalid).is_err());
    }
}

#[test]
fn fact_support_and_execution_entries_preserve_their_json_text_boundaries() {
    let entries = [
        EvidenceLineageEntryDto::Fact {
            identity_json: r#"{"versionId":"fact-id"}"#.into(),
            content_sha256: "a".repeat(64),
            definition_json: r#"{"nativeVersions":[{"seqno":18446744073709551615}]}"#.into(),
            relation: transport::dto::evidence_lineage::EvidenceLineageRelationDto::RequiredInput,
            ledger_sequence: "9007199254740993".into(),
        },
        EvidenceLineageEntryDto::Support {
            link_json: r#"{"id":"support","member":{"revision":18446744073709551615}}"#.into(),
        },
        EvidenceLineageEntryDto::Execution {
            link_json: r#"{"id":"execution","verification":{"bytes":18446744073709551615}}"#.into(),
        },
    ];
    for entry in entries {
        entry.validate().unwrap();
        let wire = serde_json::to_value(&entry).unwrap();
        let restored: EvidenceLineageEntryDto = serde_json::from_value(wire).unwrap();
        assert_eq!(restored, entry);
    }
}
