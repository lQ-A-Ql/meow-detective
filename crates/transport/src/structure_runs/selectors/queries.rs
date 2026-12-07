use super::super::{invalid, primitives, required};
use crate::{
    proto::meow::structure::{primitives::v1::Empty, selectors::queries::v1 as wire},
    CommandError,
};
use domain::structure as model;

pub(super) fn key_input(value: wire::KeyRange) -> Result<model::TargetKeyRange, CommandError> {
    use wire::key_range::Range;
    Ok(match required(value.range, "key range")? {
        Range::All(_) => model::TargetKeyRange::All,
        Range::Exact(key) => model::TargetKeyRange::Exact { key },
        Range::Interval(value) => model::TargetKeyRange::Interval {
            lower: value.lower.map(|value| model::TargetKeyBound {
                key: value.key,
                inclusive: value.inclusive,
            }),
            upper: value.upper.map(|value| model::TargetKeyBound {
                key: value.key,
                inclusive: value.inclusive,
            }),
            ordering: match required(
                required(value.ordering, "key ordering")?.ordering,
                "key ordering",
            )? {
                wire::key_ordering::Ordering::Bytewise(_) => model::TargetKeyOrdering::Bytewise,
                wire::key_ordering::Ordering::NativeComparatorId(comparator_id) => {
                    model::TargetKeyOrdering::Native { comparator_id }
                }
            },
        },
    })
}

pub(super) fn key(value: &model::TargetKeyRange) -> wire::KeyRange {
    use wire::key_range::Range;
    wire::KeyRange {
        range: Some(match value {
            model::TargetKeyRange::All => Range::All(Empty {}),
            model::TargetKeyRange::Exact { key } => Range::Exact(key.clone()),
            model::TargetKeyRange::Interval {
                lower,
                upper,
                ordering,
            } => Range::Interval(wire::KeyInterval {
                lower: lower.as_ref().map(|value| wire::KeyBound {
                    key: value.key.clone(),
                    inclusive: value.inclusive,
                }),
                upper: upper.as_ref().map(|value| wire::KeyBound {
                    key: value.key.clone(),
                    inclusive: value.inclusive,
                }),
                ordering: Some(wire::KeyOrdering {
                    ordering: Some(match ordering {
                        model::TargetKeyOrdering::Bytewise => {
                            wire::key_ordering::Ordering::Bytewise(Empty {})
                        }
                        model::TargetKeyOrdering::Native { comparator_id } => {
                            wire::key_ordering::Ordering::NativeComparatorId(comparator_id.clone())
                        }
                    }),
                }),
            }),
        }),
    }
}

pub(super) fn namespace_input(
    value: wire::NamespaceQuery,
) -> Result<model::NamespaceQuery, CommandError> {
    use wire::{namespace_filter::Filter, namespace_ordering::Ordering};
    let filters = value
        .filters
        .into_iter()
        .map(|value| {
            Ok(match required(value.filter, "namespace filter")? {
                Filter::NamePrefix(value) => model::NamespaceFilter::NamePrefix { value },
                Filter::PathPrefix(value) => model::NamespaceFilter::PathPrefix { value },
                Filter::EntryKind(native_kind) => model::NamespaceFilter::EntryKind { native_kind },
                Filter::NativePredicate(value) => model::NamespaceFilter::NativePredicate {
                    predicate_id: value.predicate_id,
                    value: value.value,
                },
            })
        })
        .collect::<Result<_, CommandError>>()?;
    Ok(model::NamespaceQuery {
        filters,
        fields: value.fields.into_iter().collect(),
        ordering: match required(
            required(value.ordering, "namespace ordering")?.ordering,
            "namespace ordering",
        )? {
            Ordering::NativeOrderingId(ordering_id) => {
                model::NamespaceOrdering::Native { ordering_id }
            }
            Ordering::NameAscending(_) => model::NamespaceOrdering::NameAscending,
            Ordering::NameDescending(_) => model::NamespaceOrdering::NameDescending,
        },
        page_size: value.page_size,
        cursor: value.cursor,
    })
}

pub(super) fn namespace(value: &model::NamespaceQuery) -> wire::NamespaceQuery {
    use wire::{namespace_filter::Filter, namespace_ordering::Ordering};
    wire::NamespaceQuery {
        filters: value
            .filters
            .iter()
            .map(|value| wire::NamespaceFilter {
                filter: Some(match value {
                    model::NamespaceFilter::NamePrefix { value } => {
                        Filter::NamePrefix(value.clone())
                    }
                    model::NamespaceFilter::PathPrefix { value } => {
                        Filter::PathPrefix(value.clone())
                    }
                    model::NamespaceFilter::EntryKind { native_kind } => {
                        Filter::EntryKind(native_kind.clone())
                    }
                    model::NamespaceFilter::NativePredicate {
                        predicate_id,
                        value,
                    } => Filter::NativePredicate(wire::NativePredicate {
                        predicate_id: predicate_id.clone(),
                        value: value.clone(),
                    }),
                }),
            })
            .collect(),
        fields: value.fields.iter().cloned().collect(),
        ordering: Some(wire::NamespaceOrdering {
            ordering: Some(match &value.ordering {
                model::NamespaceOrdering::Native { ordering_id } => {
                    Ordering::NativeOrderingId(ordering_id.clone())
                }
                model::NamespaceOrdering::NameAscending => Ordering::NameAscending(Empty {}),
                model::NamespaceOrdering::NameDescending => Ordering::NameDescending(Empty {}),
            }),
        }),
        page_size: value.page_size,
        cursor: value.cursor.clone(),
    }
}

pub(super) fn runtime_input(
    value: wire::RuntimeScope,
) -> Result<model::RuntimeScope, CommandError> {
    Ok(match required(value.scope, "runtime scope")? {
        wire::runtime_scope::Scope::Snapshot(_) => model::RuntimeScope::Snapshot,
        wire::runtime_scope::Scope::ProcessId(process_id) => {
            model::RuntimeScope::Process { process_id }
        }
        wire::runtime_scope::Scope::Region(value) => model::RuntimeScope::Region {
            process_id: value.process_id,
            region_id: value.region_id,
            range: value.range.map(primitives::range_input).transpose()?,
        },
    })
}

pub(super) fn runtime(value: &model::RuntimeScope) -> wire::RuntimeScope {
    wire::RuntimeScope {
        scope: Some(match value {
            model::RuntimeScope::Snapshot => wire::runtime_scope::Scope::Snapshot(Empty {}),
            model::RuntimeScope::Process { process_id } => {
                wire::runtime_scope::Scope::ProcessId(*process_id)
            }
            model::RuntimeScope::Region {
                process_id,
                region_id,
                range,
            } => wire::runtime_scope::Scope::Region(wire::RuntimeRegion {
                process_id: *process_id,
                region_id: region_id.clone(),
                range: range.as_ref().map(primitives::range),
            }),
        }),
    }
}

pub(super) fn time_input(
    value: wire::EventTimeRange,
) -> Result<model::TargetEventTimeRange, CommandError> {
    Ok(model::TargetEventTimeRange {
        clock: match value.clock.as_str() {
            "event" => model::TargetEventClock::Event,
            "observation" => model::TargetEventClock::Observation,
            "reception" => model::TargetEventClock::Reception,
            _ => return Err(invalid()),
        },
        start_unix_ms: value.start_unix_ms,
        end_unix_ms: value.end_unix_ms,
    })
}

pub(super) fn time(value: &model::TargetEventTimeRange) -> wire::EventTimeRange {
    wire::EventTimeRange {
        clock: match value.clock {
            model::TargetEventClock::Event => "event",
            model::TargetEventClock::Observation => "observation",
            model::TargetEventClock::Reception => "reception",
        }
        .into(),
        start_unix_ms: value.start_unix_ms,
        end_unix_ms: value.end_unix_ms,
    }
}

pub(super) fn event_ordering_input(
    value: &str,
) -> Result<model::TargetEventOrdering, CommandError> {
    Ok(match value {
        "native_sequence" => model::TargetEventOrdering::NativeSequence,
        "event_time" => model::TargetEventOrdering::EventTime,
        "observation_time" => model::TargetEventOrdering::ObservationTime,
        "reception_time" => model::TargetEventOrdering::ReceptionTime,
        _ => return Err(invalid()),
    })
}

pub(super) fn event_ordering(value: model::TargetEventOrdering) -> &'static str {
    match value {
        model::TargetEventOrdering::NativeSequence => "native_sequence",
        model::TargetEventOrdering::EventTime => "event_time",
        model::TargetEventOrdering::ObservationTime => "observation_time",
        model::TargetEventOrdering::ReceptionTime => "reception_time",
    }
}
