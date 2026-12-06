use serde_json::{json, Value};
use transport::dto::evidence_lineage::{
    EvidenceLineageConfidenceDto, EvidenceLineageEntryDto, EvidenceLineageExecutionSummaryDto,
    EvidenceLineageFactSummaryDto, EvidenceLineageKindDto, EvidenceLineagePageDto,
    EvidenceLineageReferenceDto, EvidenceLineageRequestDto, EvidenceLineageScopeDto,
    EvidenceLineageScopeKindDto, EvidenceLineageSupportSummaryDto,
    EvidenceLineageVerificationKindDto,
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

fn reference() -> EvidenceLineageReferenceDto {
    EvidenceLineageReferenceDto {
        reference_json: request()["subjectJson"].as_str().unwrap().into(),
        kind: EvidenceLineageKindDto::SourceRevision,
        case_id: "case".into(),
        source_id: Some("source".into()),
        revision: Some(u64::MAX.to_string()),
        generation: None,
        local_id: None,
        observation_id: None,
        object_version_id: None,
        assertion_version_id: None,
        receipt_id: None,
    }
}

fn scope() -> EvidenceLineageScopeDto {
    EvidenceLineageScopeDto {
        space: EvidenceLineageScopeKindDto::Subject,
        target_size: None,
        ranges: vec![],
        name: None,
        selector_sha256: None,
    }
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
            "linked": true,
            "summary": {
                "reference": reference(),
                "availability": {"status":"available"}
            }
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
            summary: EvidenceLineageFactSummaryDto {
                subject: reference(),
                predicate: "metadata-observation".into(),
                confidence: EvidenceLineageConfidenceDto::Candidate,
                scope: scope(),
                native_versions: vec![r#"{"seqno":18446744073709551615}"#.into()],
                assessment_rule: "observed-metadata".into(),
                parser_id: "native-metadata".into(),
                parser_version: "1".into(),
                policy_version: "1".into(),
            },
        },
        EvidenceLineageEntryDto::Support {
            link_json: r#"{"id":"support","member":{"revision":18446744073709551615}}"#.into(),
            summary: EvidenceLineageSupportSummaryDto {
                link_id: "support".into(),
                assertion_version_id: "fact-id".into(),
                relation: transport::dto::evidence_lineage::EvidenceLineageRelationDto::Observation,
                subject: reference(),
                input: reference(),
                required: false,
                group: None,
                member: None,
            },
        },
        EvidenceLineageEntryDto::Execution {
            link_json: r#"{"id":"execution","verification":{"bytes":18446744073709551615}}"#.into(),
            summary: EvidenceLineageExecutionSummaryDto {
                link_id: "execution".into(),
                subject: reference(),
                run_id: "run".into(),
                work_key: "work".into(),
                attempt_id: "attempt".into(),
                receipt_id: "receipt".into(),
                verification_kind: EvidenceLineageVerificationKindDto::MetadataAnalysis,
                scope: scope(),
                coverage: None,
            },
        },
    ];
    for entry in entries {
        entry.validate().unwrap();
        let wire = serde_json::to_value(&entry).unwrap();
        let restored: EvidenceLineageEntryDto = serde_json::from_value(wire).unwrap();
        assert_eq!(restored, entry);
    }
}

#[test]
fn display_reference_requires_text_revision_and_closed_kinds() {
    let value = serde_json::to_value(reference()).unwrap();
    assert_eq!(value["revision"], u64::MAX.to_string());
    for (field, invalid) in [
        ("revision", json!(u64::MAX)),
        ("kind", json!("unregistered_kind")),
        ("sourcePath", json!("unauthorized")),
    ] {
        let mut changed = value.clone();
        changed[field] = invalid;
        assert!(serde_json::from_value::<EvidenceLineageReferenceDto>(changed).is_err());
    }
    let mut missing = reference();
    missing.source_id = None;
    missing.revision = None;
    assert!(missing.validate().is_err());
}

#[test]
fn evaluator_availability_reasons_round_trip_with_their_public_names() {
    use transport::dto::evidence_lineage::EvidenceLineageUnavailableReasonDto;
    for (reason, name) in [
        (
            EvidenceLineageUnavailableReasonDto::NativeVersionChanged,
            "native_version_changed",
        ),
        (
            EvidenceLineageUnavailableReasonDto::ParserChanged,
            "parser_changed",
        ),
        (
            EvidenceLineageUnavailableReasonDto::PolicyChanged,
            "policy_changed",
        ),
    ] {
        let encoded = serde_json::to_value(reason).unwrap();
        assert_eq!(encoded, json!(name));
        assert_eq!(
            serde_json::from_value::<EvidenceLineageUnavailableReasonDto>(encoded).unwrap(),
            reason
        );
    }
}

#[test]
fn support_semantics_and_scopes_round_trip_without_changing_native_integer_text() {
    use transport::dto::evidence_lineage::{
        EvidenceLineageRangeDto, EvidenceLineageSupportGroupDto, EvidenceLineageSupportMemberDto,
        EvidenceLineageSupportSemanticsDto,
    };
    let scope = EvidenceLineageScopeDto {
        space: EvidenceLineageScopeKindDto::Bytes,
        target_size: Some(u64::MAX.to_string()),
        ranges: vec![EvidenceLineageRangeDto {
            start: "9007199254740993".into(),
            length: "4096".into(),
        }],
        name: None,
        selector_sha256: None,
    };
    for semantics in [
        EvidenceLineageSupportSemanticsDto::AllRequired,
        EvidenceLineageSupportSemanticsDto::SelectedReplica {
            selected: reference(),
            selection_witness_sha256: "a".repeat(64),
        },
        EvidenceLineageSupportSemanticsDto::NativeRecovery {
            algorithm_id: "native-recovery".into(),
            algorithm_version: "1".into(),
            parameters_sha256: "b".repeat(64),
            version_witness_sha256: "c".repeat(64),
            version_conditions: vec!["original-object-version".into()],
        },
    ] {
        let value = EvidenceLineageSupportSummaryDto {
            link_id: "support".into(),
            assertion_version_id: "fixed-assessment".into(),
            relation: transport::dto::evidence_lineage::EvidenceLineageRelationDto::RequiredInput,
            subject: reference(),
            input: reference(),
            required: true,
            group: Some(EvidenceLineageSupportGroupDto {
                group_id: "group".into(),
                scope: scope.clone(),
                semantics,
                member_count: "2".into(),
            }),
            member: Some(EvidenceLineageSupportMemberDto {
                role: "data".into(),
                scope: scope.clone(),
                slot: Some(u32::MAX),
            }),
        };
        value.validate().unwrap();
        let wire = serde_json::to_value(&value).unwrap();
        assert_eq!(wire["member"]["scope"]["targetSize"], u64::MAX.to_string());
        assert_eq!(
            wire["member"]["scope"]["ranges"][0]["start"],
            "9007199254740993"
        );
        let restored: EvidenceLineageSupportSummaryDto = serde_json::from_value(wire).unwrap();
        assert_eq!(restored, value);
    }
}
