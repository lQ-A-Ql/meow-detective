use serde_json::{json, Value};
use transport::dto::evidence_lineage::EvidenceLineagePageDto;
use transport::dto::{StructureCoverageSummaryDto, StructureTargetDto};

fn context() -> Value {
    json!({
        "viewId": "view", "nativeNamespace": "catalog",
        "version": {
            "adapterId": "native", "nativeKind": "snapshot",
            "nativeValue": "{\"generation\":18446744073709551615}",
            "witnessSha256": "a".repeat(64)
        }
    })
}

fn round_trip(wire: Value) {
    let summary: StructureCoverageSummaryDto = serde_json::from_value(wire.clone()).unwrap();
    summary.validate().unwrap();
    assert_eq!(serde_json::to_value(&summary).unwrap(), wire);
    assert_eq!(
        serde_json::from_str::<StructureCoverageSummaryDto>(
            &serde_json::to_string(&summary).unwrap()
        )
        .unwrap(),
        summary
    );
    let reference = r#"{"kind":"source_revision","sourceRevision":{"caseId":"case","sourceId":"source","revision":18446744073709551615}}"#;
    let page_wire = json!({
        "subjectJson": reference,
        "manifestSha256": "a".repeat(64),
        "highWater": "18446744073709551615",
        "nodesVisited": "1",
        "edgesVisited": "1",
        "entries": [{
            "kind": "execution",
            "linkJson": r#"{"id":"execution","verification":{"bytes":18446744073709551615}}"#,
            "summary": {
                "linkId": "execution",
                "subject": {
                    "referenceJson": reference, "kind": "source_revision",
                    "caseId": "case", "sourceId": "source", "revision": "18446744073709551615",
                },
                "runId": "run", "workKey": "work", "attemptId": "attempt", "receiptId": "receipt",
                "verificationKind": "metadata_analysis",
                "scope": {"space":"subject","ranges":[]},
                "coverage": wire,
            },
        }],
        "stopReasons": [],
    });
    let page: EvidenceLineagePageDto = serde_json::from_value(page_wire.clone()).unwrap();
    page.validate().unwrap();
    assert_eq!(serde_json::to_value(&page).unwrap(), page_wire);
    assert_eq!(
        serde_json::from_str::<EvidenceLineagePageDto>(&serde_json::to_string(&page).unwrap())
            .unwrap(),
        page
    );
}

fn bytes() -> Value {
    json!({
        "complete": false, "hasProvenPortion": true,
        "coverage": {
            "space":"bytes", "targetSize":"18446744073709551615",
            "requestedBytes":"9007199254740993", "verifiedBytes":"9007199254740989",
            "nativeHoleBytes":"1", "unknownBytes":"2", "unreadableBytes":"1",
            "requested":[{"start":"0","length":"9007199254740993"}],
            "verified":[{"start":"0","length":"9007199254740989"}],
            "nativeHoles":[{"start":"9007199254740989","length":"1"}],
            "unknown":[{"start":"9007199254740990","length":"2"}],
            "unreadable":[{"start":"9007199254740992","length":"1"}]
        }
    })
}

#[test]
fn byte_summary_preserves_every_u64_as_canonical_text() {
    round_trip(bytes());
    for invalid in [
        json!(9007199254740993u64),
        json!("01"),
        json!("-1"),
        json!("18446744073709551616"),
    ] {
        let mut wire = bytes();
        wire["coverage"]["requestedBytes"] = invalid;
        assert!(serde_json::from_value::<StructureCoverageSummaryDto>(wire).is_err());
    }
    let mut wire = bytes();
    wire["coverage"]["requested"][0]["start"] = json!("18446744073709551615");
    assert!(serde_json::from_value::<StructureCoverageSummaryDto>(wire).is_err());
}

#[test]
fn namespace_summary_has_actual_pages_eof_and_opaque_native_version_text() {
    let wire = json!({
        "complete": true, "hasProvenPortion": true,
        "coverage": {
            "space":"namespace", "context":context(), "rootId":"root",
            "querySha256":"b".repeat(64), "orderingId":"ordinal",
            "verifiedObjects":"18446744073709551615", "verifiedPages":"1", "observedPages":"1",
            "verifiedEof":true, "eofWitnessSha256":"c".repeat(64)
        }
    });
    round_trip(wire.clone());
    let mut invalid = wire.clone();
    invalid["coverage"]["eofWitnessSha256"] = Value::Null;
    assert!(serde_json::from_value::<StructureCoverageSummaryDto>(invalid).is_err());
    let mut invalid = wire;
    invalid["coverage"]["verifiedPages"] = json!("2");
    assert!(serde_json::from_value::<StructureCoverageSummaryDto>(invalid).is_err());
}

#[test]
fn key_ranges_and_event_sequence_boundaries_do_not_claim_object_counts() {
    let range = json!({"lower":{"kind":"unbounded_start"},"upper":{"kind":"unbounded_end"}});
    let keys = json!({
        "complete":true, "hasProvenPortion":true,
        "coverage":{
            "space":"keys","context":context(),"comparatorId":"native",
            "sortKeyEncodingId":"sort-v1","orderingWitnessSha256":"d".repeat(64),
            "requested":[range.clone()],"verified":[range],"tombstones":[],"unknown":[],"unreadable":[]
        }
    });
    round_trip(keys.clone());
    assert!(keys["coverage"].get("verifiedObjects").is_none());
    let sequence = json!({"first":"0","lastInclusive":"18446744073709551615"});
    let events = json!({
        "complete":true,"hasProvenPortion":true,
        "coverage":{
            "space":"events","context":context(),"sequenceDomain":"journal",
            "nativeOrderingId":"native-v1","ordering":"event_time",
            "requested":[sequence.clone()],"verified":[sequence],"nativeGaps":[],"unknown":[],"unreadable":[],
            "eventClock":{"kind":"fixed_offset","seconds":"-3600","uncertaintyNanoseconds":"9007199254740993"}
        }
    });
    round_trip(events.clone());
    assert!(events["coverage"].get("verifiedObjects").is_none());
    let mut invalid = events;
    invalid["coverage"]
        .as_object_mut()
        .unwrap()
        .remove("eventClock");
    assert!(serde_json::from_value::<StructureCoverageSummaryDto>(invalid).is_err());
}

#[test]
fn runtime_components_and_unresolved_selectors_keep_their_exact_scope() {
    let component = json!({"kind":"memory_region","processId":"18446744073709551615",
        "range":{"start":"9007199254740993","length":"4096"}});
    round_trip(json!({
        "complete":false,"hasProvenPortion":false,
        "coverage":{
            "space":"runtime","context":context(),"snapshotId":"snapshot",
            "requestedComponents":"1","capturedComponents":"0","notCapturedComponents":"0",
            "unavailableComponents":"0","unknownComponents":"1",
            "requested":[component.clone()],"captured":[],"notCaptured":[],"unavailable":[],"unknown":[component]
        }
    }));
    round_trip(json!({
        "complete":false,"hasProvenPortion":false,
        "coverage":{
            "space":"unresolved",
            "selector":{"kind":"block","viewId":"view","range":{"start":"9007199254740993","length":"4096"}},
            "selectorJson":"{\"kind\":\"block\",\"viewId\":\"view\",\"range\":{\"start\":9007199254740993,\"length\":4096}}"
        }
    }));
    let mut unknown = bytes();
    unknown["coverage"]["verifiedObjects"] = json!("99");
    assert!(serde_json::from_value::<StructureCoverageSummaryDto>(unknown).is_err());
}

#[test]
fn target_wire_requires_the_strong_coverage_projection() {
    let wire = json!({
        "targetId":"target","status":"partial","coverageJson":"{\"space\":\"bytes\"}","lineageSubjects":[],"sourceLineageSubjects":[],
        "resultJson":"{\"targetId\":\"target\",\"status\":\"partial\",\"coverage\":{\"space\":\"bytes\"}}"
    });
    assert!(serde_json::from_value::<StructureTargetDto>(wire).is_err());
}
