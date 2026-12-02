use domain::structure::{EventCoverage, EventOrdering, KeyCoverage, RuntimeCoverage};
use transport::dto::StructureCoverageDetailsDto as Details;

use super::ranges;

pub(super) fn keys(value: &KeyCoverage) -> Details {
    Details::Keys {
        context: ranges::context(&value.context),
        comparator_id: value.ordering.comparator_id.clone(),
        sort_key_encoding_id: value.ordering.sort_key_encoding_id.clone(),
        ordering_witness_sha256: value.ordering.witness_sha256.clone(),
        requested: value.requested.iter().map(ranges::key).collect(),
        verified: value.verified.iter().map(ranges::key).collect(),
        tombstones: value.tombstones.iter().map(ranges::key).collect(),
        unknown: value.unknown.iter().map(ranges::key).collect(),
        unreadable: value.unreadable.iter().map(ranges::key).collect(),
    }
}

pub(super) fn events(value: &EventCoverage) -> Details {
    Details::Events {
        context: ranges::context(&value.context),
        sequence_domain: value.sequence_domain.clone(),
        native_ordering_id: value.native_ordering_id.clone(),
        ordering: match value.ordering {
            EventOrdering::NativeSequence => "native_sequence",
            EventOrdering::EventTime => "event_time",
            EventOrdering::ObservationTime => "observation_time",
            EventOrdering::ReceiptTime => "receipt_time",
            EventOrdering::Unordered => "unordered",
        }
        .into(),
        requested: value.requested.iter().map(ranges::sequence).collect(),
        verified: value.verified.iter().map(ranges::sequence).collect(),
        native_gaps: value.native_gaps.iter().map(ranges::sequence).collect(),
        unknown: value.unknown.iter().map(ranges::sequence).collect(),
        unreadable: value.unreadable.iter().map(ranges::sequence).collect(),
        event_clock: value.event_clock.as_ref().map(ranges::clock),
        observation_clock: value.observation_clock.as_ref().map(ranges::clock),
        receipt_clock: value.receipt_clock.as_ref().map(ranges::clock),
    }
}

pub(super) fn runtime(value: &RuntimeCoverage) -> Details {
    Details::Runtime {
        context: ranges::context(&value.context),
        snapshot_id: value.snapshot_id.clone(),
        requested_components: value.requested.len().to_string(),
        captured_components: value.captured.len().to_string(),
        not_captured_components: value.not_captured.len().to_string(),
        unavailable_components: value.unavailable.len().to_string(),
        unknown_components: value.unknown.len().to_string(),
        requested: value.requested.iter().map(ranges::component).collect(),
        captured: value.captured.iter().map(ranges::component).collect(),
        not_captured: value.not_captured.iter().map(ranges::component).collect(),
        unavailable: value.unavailable.iter().map(ranges::component).collect(),
        unknown: value.unknown.iter().map(ranges::component).collect(),
    }
}
