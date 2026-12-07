use super::super::primitives;
use crate::proto::meow::structure::{
    coverage::{
        context::v1 as context, events::v1 as events, keys::v1 as keys, runtime::v1 as runtime,
    },
    primitives::v1::Empty,
};
use domain::structure as model;

pub(super) fn context(value: &model::CoverageContext) -> context::CoverageContext {
    context::CoverageContext {
        view_id: value.view_id.clone(),
        native_namespace: value.native_namespace.clone(),
        version: Some(primitives::boundary(&value.version)),
    }
}

fn boundary(value: &model::KeyBoundary) -> keys::KeyBoundary {
    use keys::key_boundary::Boundary;
    keys::KeyBoundary {
        boundary: Some(match value {
            model::KeyBoundary::UnboundedStart => Boundary::UnboundedStart(Empty {}),
            model::KeyBoundary::UnboundedEnd => Boundary::UnboundedEnd(Empty {}),
            model::KeyBoundary::Before {
                native_key,
                sort_key,
            } => Boundary::Before(keys::NativeKey {
                native_key: native_key.clone(),
                sort_key: sort_key.clone(),
            }),
            model::KeyBoundary::After {
                native_key,
                sort_key,
            } => Boundary::After(keys::NativeKey {
                native_key: native_key.clone(),
                sort_key: sort_key.clone(),
            }),
        }),
    }
}

fn key_range(value: &model::NativeKeyRange) -> keys::NativeKeyRange {
    keys::NativeKeyRange {
        lower: Some(boundary(&value.lower)),
        upper: Some(boundary(&value.upper)),
    }
}

pub(super) fn keys(value: &model::KeyCoverage) -> keys::KeyCoverage {
    keys::KeyCoverage {
        context: Some(context(&value.context)),
        ordering: Some(keys::KeyOrdering {
            comparator_id: value.ordering.comparator_id.clone(),
            sort_key_encoding_id: value.ordering.sort_key_encoding_id.clone(),
            witness_sha256: value.ordering.witness_sha256.clone(),
        }),
        requested: value.requested.iter().map(key_range).collect(),
        verified: value.verified.iter().map(key_range).collect(),
        tombstones: value.tombstones.iter().map(key_range).collect(),
        unknown: value.unknown.iter().map(key_range).collect(),
        unreadable: value.unreadable.iter().map(key_range).collect(),
    }
}

fn sequence(value: &model::NativeSequenceRange) -> events::NativeSequenceRange {
    events::NativeSequenceRange {
        first: value.first,
        last_inclusive: value.last_inclusive,
    }
}

fn clock(value: &model::EventClock) -> events::EventClock {
    use events::event_clock::Basis;
    events::EventClock {
        uncertainty_nanoseconds: value.uncertainty_nanoseconds,
        basis: Some(match &value.basis {
            model::EventClockBasis::Utc => Basis::Utc(Empty {}),
            model::EventClockBasis::FixedOffset { seconds } => Basis::FixedOffsetSeconds(*seconds),
            model::EventClockBasis::TimezoneUnknown => Basis::TimezoneUnknown(Empty {}),
            model::EventClockBasis::Monotonic { clock_id } => {
                Basis::MonotonicClockId(clock_id.clone())
            }
        }),
    }
}

pub(super) fn events(value: &model::EventCoverage) -> events::EventCoverage {
    events::EventCoverage {
        context: Some(context(&value.context)),
        sequence_domain: value.sequence_domain.clone(),
        native_ordering_id: value.native_ordering_id.clone(),
        requested: value.requested.iter().map(sequence).collect(),
        verified: value.verified.iter().map(sequence).collect(),
        native_gaps: value.native_gaps.iter().map(sequence).collect(),
        unknown: value.unknown.iter().map(sequence).collect(),
        unreadable: value.unreadable.iter().map(sequence).collect(),
        ordering: match value.ordering {
            model::EventOrdering::NativeSequence => "native_sequence",
            model::EventOrdering::EventTime => "event_time",
            model::EventOrdering::ObservationTime => "observation_time",
            model::EventOrdering::ReceiptTime => "receipt_time",
            model::EventOrdering::Unordered => "unordered",
        }
        .into(),
        event_clock: value.event_clock.as_ref().map(clock),
        observation_clock: value.observation_clock.as_ref().map(clock),
        receipt_clock: value.receipt_clock.as_ref().map(clock),
    }
}

fn component(value: &model::RuntimeComponent) -> runtime::RuntimeComponent {
    use runtime::runtime_component::Component;
    runtime::RuntimeComponent {
        component: Some(match value {
            model::RuntimeComponent::Process { process_id } => {
                Component::ProcessId(process_id.clone())
            }
            model::RuntimeComponent::MemoryRegion { process_id, range } => {
                Component::MemoryRegion(runtime::MemoryRegion {
                    process_id: process_id.clone(),
                    range: Some(primitives::range(range)),
                })
            }
            model::RuntimeComponent::NativeState {
                native_kind,
                native_id,
            } => Component::NativeState(runtime::NativeState {
                native_kind: native_kind.clone(),
                native_id: native_id.clone(),
            }),
        }),
    }
}

pub(super) fn runtime(value: &model::RuntimeCoverage) -> runtime::RuntimeCoverage {
    runtime::RuntimeCoverage {
        context: Some(context(&value.context)),
        snapshot_id: value.snapshot_id.clone(),
        requested: value.requested.iter().map(component).collect(),
        captured: value.captured.iter().map(component).collect(),
        not_captured: value.not_captured.iter().map(component).collect(),
        unavailable: value.unavailable.iter().map(component).collect(),
        unknown: value.unknown.iter().map(component).collect(),
    }
}
