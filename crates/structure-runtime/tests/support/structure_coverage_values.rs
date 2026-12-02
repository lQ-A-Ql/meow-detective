use std::collections::BTreeSet;

use domain::structure::{
    ByteCoverage, ByteRange, CoverageContext, EventClock, EventClockBasis, EventCoverage,
    EventOrdering, KeyBoundary, KeyCoverage, KeyOrdering, NamespaceCoverage, NamespacePage,
    NamespacePageEnd, NativeKeyRange, NativeSequenceRange, RuntimeComponent, RuntimeCoverage,
    TargetCoverage, TargetSelector, VersionBoundary,
};

pub const LARGE: u64 = 9_007_199_254_740_993;
pub const NATIVE_VALUE: &str = "{\"generation\":18446744073709551615,\"epoch\":9007199254740993}";

pub fn context() -> CoverageContext {
    CoverageContext {
        view_id: "coverage-projection-input".into(),
        native_namespace: "projection-values".into(),
        version: VersionBoundary::new(
            "coverage-projection-test".into(),
            "snapshot".into(),
            NATIVE_VALUE.into(),
            "a".repeat(64),
        )
        .unwrap(),
    }
}

pub fn examples() -> Vec<TargetCoverage> {
    vec![
        bytes(),
        namespace(),
        keys(),
        events(),
        runtime(),
        TargetCoverage::Unresolved(TargetSelector::Block {
            view_id: "unresolved-input".into(),
            range: ByteRange::new(LARGE, 4096).unwrap(),
        }),
    ]
}

fn bytes() -> TargetCoverage {
    TargetCoverage::Bytes(ByteCoverage {
        target_size: u64::MAX,
        requested: vec![ByteRange::new(0, LARGE).unwrap()],
        verified: vec![ByteRange::new(0, LARGE - 4).unwrap()],
        native_holes: vec![ByteRange::new(LARGE - 4, 1).unwrap()],
        unknown: vec![ByteRange::new(LARGE - 3, 2).unwrap()],
        unreadable: vec![ByteRange::new(LARGE - 1, 1).unwrap()],
    })
}

fn namespace() -> TargetCoverage {
    TargetCoverage::Namespace(NamespaceCoverage {
        manifest: None,
        context: context(),
        root_id: "root".into(),
        query_sha256: "b".repeat(64),
        ordering_id: "native-order".into(),
        pages: vec![NamespacePage {
            input_cursor: None,
            first_ordinal: 0,
            object_count: u64::MAX,
            page_sha256: "c".repeat(64),
            verified: true,
            end: NamespacePageEnd::Eof {
                witness_sha256: "d".repeat(64),
            },
        }],
    })
}

fn keys() -> TargetCoverage {
    let before = KeyBoundary::Before {
        native_key: vec![0, 255],
        sort_key: vec![1],
    };
    let after = KeyBoundary::After {
        native_key: vec![0, 255],
        sort_key: vec![1],
    };
    let final_key = KeyBoundary::Before {
        native_key: vec![128],
        sort_key: vec![2],
    };
    TargetCoverage::Keys(KeyCoverage {
        context: context(),
        ordering: KeyOrdering {
            comparator_id: "native-comparator".into(),
            sort_key_encoding_id: "order-preserving-key".into(),
            witness_sha256: "e".repeat(64),
        },
        requested: vec![NativeKeyRange {
            lower: KeyBoundary::UnboundedStart,
            upper: KeyBoundary::UnboundedEnd,
        }],
        verified: vec![NativeKeyRange {
            lower: KeyBoundary::UnboundedStart,
            upper: before.clone(),
        }],
        tombstones: vec![NativeKeyRange {
            lower: before,
            upper: after.clone(),
        }],
        unknown: vec![NativeKeyRange {
            lower: after,
            upper: final_key.clone(),
        }],
        unreadable: vec![NativeKeyRange {
            lower: final_key,
            upper: KeyBoundary::UnboundedEnd,
        }],
    })
}

fn events() -> TargetCoverage {
    TargetCoverage::Events(EventCoverage {
        context: context(),
        sequence_domain: "journal-sequence".into(),
        native_ordering_id: "journal-order".into(),
        requested: vec![NativeSequenceRange {
            first: 0,
            last_inclusive: u64::MAX,
        }],
        verified: vec![NativeSequenceRange {
            first: 0,
            last_inclusive: LARGE - 1,
        }],
        native_gaps: vec![NativeSequenceRange {
            first: LARGE,
            last_inclusive: LARGE,
        }],
        unknown: vec![NativeSequenceRange {
            first: LARGE + 1,
            last_inclusive: u64::MAX - 1,
        }],
        unreadable: vec![NativeSequenceRange {
            first: u64::MAX,
            last_inclusive: u64::MAX,
        }],
        ordering: EventOrdering::ReceiptTime,
        event_clock: Some(EventClock {
            basis: EventClockBasis::FixedOffset { seconds: -3600 },
            uncertainty_nanoseconds: Some(LARGE),
        }),
        observation_clock: Some(EventClock {
            basis: EventClockBasis::TimezoneUnknown,
            uncertainty_nanoseconds: None,
        }),
        receipt_clock: Some(EventClock {
            basis: EventClockBasis::Monotonic {
                clock_id: "receipt-clock".into(),
            },
            uncertainty_nanoseconds: Some(u64::MAX),
        }),
    })
}

fn runtime() -> TargetCoverage {
    let captured = RuntimeComponent::Process {
        process_id: u64::MAX.to_string(),
    };
    let not_captured = RuntimeComponent::NativeState {
        native_kind: "process-state".into(),
        native_id: "not-captured".into(),
    };
    let unavailable = RuntimeComponent::NativeState {
        native_kind: "process-state".into(),
        native_id: "unavailable".into(),
    };
    let unknown = RuntimeComponent::MemoryRegion {
        process_id: u64::MAX.to_string(),
        range: ByteRange::new(LARGE, 4096).unwrap(),
    };
    TargetCoverage::Runtime(RuntimeCoverage {
        context: context(),
        snapshot_id: "runtime-snapshot".into(),
        requested: BTreeSet::from([
            captured.clone(),
            not_captured.clone(),
            unavailable.clone(),
            unknown.clone(),
        ]),
        captured: BTreeSet::from([captured]),
        not_captured: BTreeSet::from([not_captured]),
        unavailable: BTreeSet::from([unavailable]),
        unknown: BTreeSet::from([unknown]),
    })
}
