#[path = "structure_coverage_selectors.rs"]
mod selectors;
#[path = "../support/structure_coverage_values.rs"]
mod values;

use domain::structure::{ByteCoverage, NamespacePageEnd, TargetCoverage};
use serde_json::{json, Value};
use transport::dto::StructureCoverageSummaryDto;

use super::{project, StructureRunQueryError};

fn projections() -> Vec<Value> {
    values::examples()
        .into_iter()
        .map(|coverage| {
            coverage.validate().unwrap();
            let original = coverage.clone();
            let summary = project(&coverage).unwrap();
            let wire = serde_json::to_value(&summary).unwrap();
            assert_eq!(
                serde_json::from_value::<StructureCoverageSummaryDto>(wire.clone()).unwrap(),
                summary
            );
            assert_eq!(coverage, original);
            wire
        })
        .collect()
}

#[test]
fn all_domain_spaces_project_exact_values_and_preserve_native_version_text() {
    let projected = projections();
    let bytes = &projected[0]["coverage"];
    assert_eq!(bytes["targetSize"], json!(u64::MAX.to_string()));
    assert_eq!(bytes["requestedBytes"], json!(values::LARGE.to_string()));
    assert_eq!(
        bytes["verifiedBytes"],
        json!((values::LARGE - 4).to_string())
    );
    assert_eq!(bytes["nativeHoleBytes"], "1");
    assert_eq!(bytes["unknownBytes"], "2");
    assert_eq!(bytes["unreadableBytes"], "1");
    for (index, space) in [
        "bytes",
        "namespace",
        "keys",
        "events",
        "runtime",
        "unresolved",
    ]
    .into_iter()
    .enumerate()
    {
        let coverage = &projected[index]["coverage"];
        assert_eq!(coverage["space"], space);
        if (1..5).contains(&index) {
            assert_eq!(
                coverage["context"]["version"]["nativeValue"],
                values::NATIVE_VALUE
            );
        }
    }
    assert_eq!(
        projected[1]["coverage"]["verifiedObjects"],
        u64::MAX.to_string()
    );
    assert_eq!(projected[1]["coverage"]["verifiedPages"], "1");
    assert_eq!(projected[1]["coverage"]["observedPages"], "1");
    assert_eq!(projected[1]["coverage"]["verifiedEof"], true);
    assert_eq!(
        projected[5]["coverage"]["selector"]["range"]["start"],
        values::LARGE.to_string()
    );
}

#[test]
fn key_and_event_native_intervals_preserve_boundaries_without_object_totals() {
    let projected = projections();
    let keys = &projected[2]["coverage"];
    assert_eq!(keys["verified"][0]["upper"]["nativeKeyHex"], "00ff");
    assert_eq!(keys["verified"][0]["upper"]["sortKeyHex"], "01");
    assert_eq!(keys["tombstones"][0]["lower"]["kind"], "before");
    assert_eq!(keys["tombstones"][0]["upper"]["kind"], "after");
    let events = &projected[3]["coverage"];
    assert_eq!(events["requested"][0]["first"], "0");
    assert_eq!(
        events["requested"][0]["lastInclusive"],
        u64::MAX.to_string()
    );
    assert_eq!(events["nativeGaps"][0]["first"], values::LARGE.to_string());
    assert_eq!(events["ordering"], "receipt_time");
    assert_eq!(events["eventClock"]["seconds"], "-3600");
    assert_eq!(
        events["receiptClock"]["uncertaintyNanoseconds"],
        u64::MAX.to_string()
    );
    for coverage in [keys, events] {
        assert!(coverage.get("verifiedObjects").is_none());
        assert!(coverage.get("totalObjects").is_none());
        assert!(coverage.get("verifiedCount").is_none());
    }
}

#[test]
fn runtime_projection_keeps_each_component_class_and_large_memory_region() {
    let projected = projections();
    let runtime = &projected[4]["coverage"];
    assert_eq!(runtime["requestedComponents"], "4");
    for field in [
        "capturedComponents",
        "notCapturedComponents",
        "unavailableComponents",
        "unknownComponents",
    ] {
        assert_eq!(runtime[field], "1");
    }
    assert_eq!(runtime["captured"][0]["processId"], u64::MAX.to_string());
    assert_eq!(
        runtime["unknown"][0]["range"]["start"],
        values::LARGE.to_string()
    );
    assert_eq!(runtime["unknown"][0]["range"]["length"], "4096");
    assert_eq!(projected[4]["complete"], false);
    assert_eq!(projected[4]["hasProvenPortion"], true);
}

#[test]
fn namespace_eof_comes_from_the_verified_page_chain() {
    let mut coverage = values::examples().remove(1);
    let TargetCoverage::Namespace(namespace) = &mut coverage else {
        panic!("namespace coverage");
    };
    namespace.pages[0].end = NamespacePageEnd::More {
        cursor: "next-page".into(),
    };
    let wire = serde_json::to_value(project(&coverage).unwrap()).unwrap();
    assert_eq!(wire["complete"], false);
    assert_eq!(wire["coverage"]["verifiedEof"], false);
    assert_eq!(wire["coverage"]["nextCursor"], "next-page");
    assert!(wire["coverage"].get("eofWitnessSha256").is_none());
    let TargetCoverage::Namespace(namespace) = &mut coverage else {
        panic!("namespace coverage");
    };
    namespace.pages[0].verified = false;
    let wire = serde_json::to_value(project(&coverage).unwrap()).unwrap();
    assert_eq!(wire["hasProvenPortion"], false);
    assert_eq!(wire["coverage"]["verifiedObjects"], "0");
    assert_eq!(wire["coverage"]["verifiedPages"], "0");
    assert_eq!(wire["coverage"]["observedPages"], "1");
    assert!(wire["coverage"].get("nextCursor").is_none());
}

#[test]
fn empty_byte_target_keeps_domain_completion_without_inventing_proven_bytes() {
    let coverage = TargetCoverage::Bytes(ByteCoverage {
        target_size: 0,
        requested: vec![],
        verified: vec![],
        native_holes: vec![],
        unknown: vec![],
        unreadable: vec![],
    });
    let wire = serde_json::to_value(project(&coverage).unwrap()).unwrap();
    assert_eq!(wire["complete"], true);
    assert_eq!(wire["hasProvenPortion"], false);
    assert_eq!(wire["coverage"]["requestedBytes"], "0");
    assert_eq!(wire["coverage"]["verifiedBytes"], "0");
}

#[test]
fn invalid_domain_partition_fails_at_the_projection_boundary() {
    let mut coverage = values::examples().remove(0);
    let TargetCoverage::Bytes(bytes) = &mut coverage else {
        panic!("byte coverage");
    };
    bytes.verified.push(bytes.unknown[0]);
    assert!(matches!(
        project(&coverage),
        Err(StructureRunQueryError::InvalidStoredRecord)
    ));
}
