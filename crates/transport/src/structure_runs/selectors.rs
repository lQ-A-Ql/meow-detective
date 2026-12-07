mod queries;

use domain::structure as model;

use crate::{proto::meow::structure::selectors::v1 as wire, CommandError};

use super::{primitives, required};

pub(super) fn input(value: wire::TargetSelector) -> Result<model::TargetSelector, CommandError> {
    use wire::target_selector::Target;
    let selector = match required(value.target, "target")? {
        Target::Block(value) => model::TargetSelector::Block {
            view_id: value.view_id,
            range: primitives::range_input(required(value.range, "range")?)?,
        },
        Target::File(value) => model::TargetSelector::File {
            view_id: value.view_id,
            namespace_snapshot: value.namespace_snapshot,
            file_entry_id: domain::FileEntryId(value.file_entry_id),
            stream: value.stream,
            range: value.range.map(primitives::range_input).transpose()?,
        },
        Target::Object(value) => model::TargetSelector::Object {
            view_id: value.view_id,
            native_namespace: value.native_namespace,
            object_id: value.object_id,
            object_version: value.object_version,
            range: value.range.map(primitives::range_input).transpose()?,
        },
        Target::Key(value) => model::TargetSelector::Key {
            view_id: value.view_id,
            native_namespace: value.native_namespace,
            range: queries::key_input(required(value.range, "range")?)?,
            boundary: primitives::boundary_input(required(value.boundary, "boundary")?)?,
        },
        Target::Namespace(value) => model::TargetSelector::Namespace {
            view_id: value.view_id,
            namespace_snapshot: value.namespace_snapshot,
            root_id: value.root_id,
            query: queries::namespace_input(required(value.query, "query")?)?,
        },
        Target::Event(value) => model::TargetSelector::Event {
            view_id: value.view_id,
            sequence_domain: value.sequence_domain,
            boundary: primitives::boundary_input(required(value.boundary, "boundary")?)?,
            range: {
                let range = required(value.range, "range")?;
                model::TargetSequenceRange {
                    first: range.first,
                    last_inclusive: range.last_inclusive,
                }
            },
            time: value.time.map(queries::time_input).transpose()?,
            ordering: queries::event_ordering_input(&value.ordering)?,
        },
        Target::Runtime(value) => model::TargetSelector::Runtime {
            view_id: value.view_id,
            snapshot_id: value.snapshot_id,
            state_kind: value.state_kind,
            scope: queries::runtime_input(required(value.scope, "scope")?)?,
        },
    };
    selector.validate().map_err(|_| super::invalid())?;
    Ok(selector)
}

pub(super) fn output(value: &model::TargetSelector) -> wire::TargetSelector {
    use wire::target_selector::Target;
    wire::TargetSelector {
        target: Some(match value {
            model::TargetSelector::Block { view_id, range } => Target::Block(wire::BlockTarget {
                view_id: view_id.clone(),
                range: Some(primitives::range(range)),
            }),
            model::TargetSelector::File {
                view_id,
                namespace_snapshot,
                file_entry_id,
                stream,
                range,
            } => Target::File(wire::FileTarget {
                view_id: view_id.clone(),
                namespace_snapshot: namespace_snapshot.clone(),
                file_entry_id: file_entry_id.0.clone(),
                stream: stream.clone(),
                range: range.as_ref().map(primitives::range),
            }),
            model::TargetSelector::Object {
                view_id,
                native_namespace,
                object_id,
                object_version,
                range,
            } => Target::Object(wire::ObjectTarget {
                view_id: view_id.clone(),
                native_namespace: native_namespace.clone(),
                object_id: object_id.clone(),
                object_version: object_version.clone(),
                range: range.as_ref().map(primitives::range),
            }),
            model::TargetSelector::Key {
                view_id,
                native_namespace,
                range,
                boundary,
            } => Target::Key(wire::KeyTarget {
                view_id: view_id.clone(),
                native_namespace: native_namespace.clone(),
                range: Some(queries::key(range)),
                boundary: Some(primitives::boundary(boundary)),
            }),
            model::TargetSelector::Namespace {
                view_id,
                namespace_snapshot,
                root_id,
                query,
            } => Target::Namespace(wire::NamespaceTarget {
                view_id: view_id.clone(),
                namespace_snapshot: namespace_snapshot.clone(),
                root_id: root_id.clone(),
                query: Some(queries::namespace(query)),
            }),
            model::TargetSelector::Event {
                view_id,
                sequence_domain,
                boundary,
                range,
                time,
                ordering,
            } => Target::Event(wire::EventTarget {
                view_id: view_id.clone(),
                sequence_domain: sequence_domain.clone(),
                boundary: Some(primitives::boundary(boundary)),
                range: Some(
                    crate::proto::meow::structure::selectors::queries::v1::SequenceRange {
                        first: range.first,
                        last_inclusive: range.last_inclusive,
                    },
                ),
                time: time.as_ref().map(queries::time),
                ordering: queries::event_ordering(*ordering).into(),
            }),
            model::TargetSelector::Runtime {
                view_id,
                snapshot_id,
                state_kind,
                scope,
            } => Target::Runtime(wire::RuntimeTarget {
                view_id: view_id.clone(),
                snapshot_id: snapshot_id.clone(),
                state_kind: state_kind.clone(),
                scope: Some(queries::runtime(scope)),
            }),
        }),
    }
}
