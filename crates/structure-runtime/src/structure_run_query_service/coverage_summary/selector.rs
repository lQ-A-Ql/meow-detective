use domain::structure::{
    RuntimeScope, TargetEventOrdering, TargetKeyOrdering, TargetKeyRange, TargetSelector,
};
use transport::dto::{
    StructureCoverageSelectorDto as Selector, StructureRuntimeScopeDto, StructureTargetKeyRangeDto,
};

use super::{invalid, ranges};
use crate::structure_run_query_service::Result;

pub(super) fn project(value: &TargetSelector) -> Result<Selector> {
    Ok(match value {
        TargetSelector::Block { view_id, range } => Selector::Block {
            view_id: view_id.clone(),
            range: ranges::byte(range),
        },
        TargetSelector::File {
            view_id,
            namespace_snapshot,
            file_entry_id,
            stream,
            range,
        } => Selector::File {
            view_id: view_id.clone(),
            namespace_snapshot: namespace_snapshot.clone(),
            file_entry_id: file_entry_id.0.clone(),
            stream: stream.clone(),
            range: range.as_ref().map(ranges::byte),
        },
        TargetSelector::Object {
            view_id,
            native_namespace,
            object_id,
            object_version,
            range,
        } => Selector::Object {
            view_id: view_id.clone(),
            native_namespace: native_namespace.clone(),
            object_id: object_id.clone(),
            object_version: object_version.clone(),
            range: range.as_ref().map(ranges::byte),
        },
        TargetSelector::Key {
            view_id,
            native_namespace,
            range,
            boundary,
        } => Selector::Key {
            view_id: view_id.clone(),
            native_namespace: native_namespace.clone(),
            range: key_range(range),
            boundary: ranges::version(boundary),
        },
        TargetSelector::Namespace {
            view_id,
            namespace_snapshot,
            root_id,
            query,
        } => Selector::Namespace {
            view_id: view_id.clone(),
            namespace_snapshot: namespace_snapshot.clone(),
            root_id: root_id.clone(),
            query_json: serde_json::to_string(query).map_err(|_| invalid())?,
        },
        value @ TargetSelector::Event { .. } => event(value)?,
        TargetSelector::Runtime {
            view_id,
            snapshot_id,
            state_kind,
            scope,
        } => Selector::Runtime {
            view_id: view_id.clone(),
            snapshot_id: snapshot_id.clone(),
            state_kind: state_kind.clone(),
            scope: runtime_scope(scope),
        },
    })
}

fn event(value: &TargetSelector) -> Result<Selector> {
    let TargetSelector::Event {
        view_id,
        sequence_domain,
        boundary,
        range,
        time,
        ordering,
    } = value
    else {
        return Err(invalid());
    };
    Ok(Selector::Event {
        view_id: view_id.clone(),
        sequence_domain: sequence_domain.clone(),
        boundary: ranges::version(boundary),
        first: range.first.map(|value| value.to_string()),
        last_inclusive: range.last_inclusive.map(|value| value.to_string()),
        time_json: time
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .map_err(|_| invalid())?,
        ordering: match ordering {
            TargetEventOrdering::NativeSequence => "native_sequence",
            TargetEventOrdering::EventTime => "event_time",
            TargetEventOrdering::ObservationTime => "observation_time",
            TargetEventOrdering::ReceptionTime => "reception_time",
        }
        .into(),
    })
}

fn runtime_scope(value: &RuntimeScope) -> StructureRuntimeScopeDto {
    match value {
        RuntimeScope::Snapshot => StructureRuntimeScopeDto::Snapshot,
        RuntimeScope::Process { process_id } => StructureRuntimeScopeDto::Process {
            process_id: process_id.to_string(),
        },
        RuntimeScope::Region {
            process_id,
            region_id,
            range,
        } => StructureRuntimeScopeDto::Region {
            process_id: process_id.map(|value| value.to_string()),
            region_id: region_id.clone(),
            range: range.as_ref().map(ranges::byte),
        },
    }
}

fn key_range(value: &TargetKeyRange) -> StructureTargetKeyRangeDto {
    match value {
        TargetKeyRange::All => StructureTargetKeyRangeDto::All,
        TargetKeyRange::Exact { key } => StructureTargetKeyRangeDto::Exact {
            key_hex: hex::encode(key),
        },
        TargetKeyRange::Interval {
            lower,
            upper,
            ordering,
        } => StructureTargetKeyRangeDto::Interval {
            lower_key_hex: lower.as_ref().map(|value| hex::encode(&value.key)),
            lower_inclusive: lower.as_ref().map(|value| value.inclusive),
            upper_key_hex: upper.as_ref().map(|value| hex::encode(&value.key)),
            upper_inclusive: upper.as_ref().map(|value| value.inclusive),
            ordering: match ordering {
                TargetKeyOrdering::Bytewise => "bytewise",
                TargetKeyOrdering::Native { .. } => "native",
            }
            .into(),
            comparator_id: match ordering {
                TargetKeyOrdering::Bytewise => None,
                TargetKeyOrdering::Native { comparator_id } => Some(comparator_id.clone()),
            },
        },
    }
}
