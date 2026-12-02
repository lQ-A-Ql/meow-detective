use std::collections::BTreeSet;

use domain::structure::{
    ByteRange, NamespaceOrdering, NamespaceQuery, RuntimeScope, TargetEventClock,
    TargetEventOrdering, TargetEventTimeRange, TargetKeyBound, TargetKeyOrdering, TargetKeyRange,
    TargetSelector, TargetSequenceRange,
};
use serde_json::Value;
use transport::dto::StructureCoverageSummaryDto;

use super::{project, values};
use domain::structure::TargetCoverage;

#[test]
fn every_unresolved_selector_preserves_original_json_and_safe_integer_projection() {
    for selector in selectors() {
        selector.validate().unwrap();
        let original = serde_json::to_string(&selector).unwrap();
        let summary = project(&TargetCoverage::Unresolved(selector.clone())).unwrap();
        assert!(!summary.complete);
        assert!(!summary.has_proven_portion);
        let wire = serde_json::to_value(&summary).unwrap();
        assert_eq!(wire["coverage"]["selectorJson"], original);
        assert_eq!(
            serde_json::from_value::<StructureCoverageSummaryDto>(wire.clone()).unwrap(),
            summary
        );
        let projected = &wire["coverage"]["selector"];
        assert_eq!(projected["viewId"], selector.view_id());
        assert_eq!(
            projected["kind"],
            serde_json::to_value(&selector).unwrap()["kind"]
        );
        assert_safe_numbers(projected);
    }
}

fn assert_safe_numbers(value: &Value) {
    match value {
        Value::Number(_) => panic!("coverage selector contains a JSON number"),
        Value::Object(fields) => fields.values().for_each(assert_safe_numbers),
        Value::Array(values) => values.iter().for_each(assert_safe_numbers),
        _ => {}
    }
}

fn selectors() -> Vec<TargetSelector> {
    let mut selectors = vec![
        TargetSelector::File {
            view_id: "selector-view".into(),
            namespace_snapshot: values::NATIVE_VALUE.into(),
            file_entry_id: domain::FileEntryId("file-id".into()),
            stream: Some("named-stream".into()),
            range: Some(ByteRange::new(values::LARGE, 4096).unwrap()),
        },
        TargetSelector::Object {
            view_id: "selector-view".into(),
            native_namespace: "objects".into(),
            object_id: "object-id".into(),
            object_version: values::NATIVE_VALUE.into(),
            range: None,
        },
        TargetSelector::Namespace {
            view_id: "selector-view".into(),
            namespace_snapshot: values::NATIVE_VALUE.into(),
            root_id: "root-id".into(),
            query: NamespaceQuery {
                filters: BTreeSet::new(),
                fields: BTreeSet::from(["name".into()]),
                ordering: NamespaceOrdering::NameAscending,
                page_size: 512,
                cursor: Some("actual-request-cursor".into()),
            },
        },
    ];
    for range in [
        TargetKeyRange::All,
        TargetKeyRange::Exact { key: vec![] },
        TargetKeyRange::Interval {
            lower: Some(TargetKeyBound {
                key: vec![0, 255],
                inclusive: true,
            }),
            upper: None,
            ordering: TargetKeyOrdering::Bytewise,
        },
        TargetKeyRange::Interval {
            lower: None,
            upper: Some(TargetKeyBound {
                key: vec![128],
                inclusive: false,
            }),
            ordering: TargetKeyOrdering::Native {
                comparator_id: "native-order".into(),
            },
        },
    ] {
        selectors.push(TargetSelector::Key {
            view_id: "selector-view".into(),
            native_namespace: "keys".into(),
            range,
            boundary: values::context().version,
        });
    }
    for ordering in [
        TargetEventOrdering::NativeSequence,
        TargetEventOrdering::EventTime,
        TargetEventOrdering::ObservationTime,
        TargetEventOrdering::ReceptionTime,
    ] {
        selectors.push(TargetSelector::Event {
            view_id: "selector-view".into(),
            sequence_domain: "event-sequence".into(),
            boundary: values::context().version,
            range: TargetSequenceRange {
                first: Some(values::LARGE),
                last_inclusive: Some(u64::MAX),
            },
            time: Some(TargetEventTimeRange {
                clock: TargetEventClock::Reception,
                start_unix_ms: i64::MIN,
                end_unix_ms: i64::MAX,
            }),
            ordering,
        });
    }
    for scope in [
        RuntimeScope::Snapshot,
        RuntimeScope::Process {
            process_id: u64::MAX,
        },
        RuntimeScope::Region {
            process_id: Some(u64::MAX),
            region_id: "region".into(),
            range: Some(ByteRange::new(values::LARGE, 4096).unwrap()),
        },
    ] {
        selectors.push(TargetSelector::Runtime {
            view_id: "selector-view".into(),
            snapshot_id: values::NATIVE_VALUE.into(),
            state_kind: "memory".into(),
            scope,
        });
    }
    selectors
}
