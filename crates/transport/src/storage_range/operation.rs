use domain::structure as model;
use domain::structure::ReadOperation as Model;

use super::identity::{address_space, algorithm, capture, mapping, range};
use crate::proto::meow::structure::operations::v1 as wire;
use wire::read_operation::Operation;

pub(super) fn plan(value: model::ReadOperationPlan) -> wire::ReadOperationPlan {
    wire::ReadOperationPlan {
        view_id: value.view_id,
        target_id: value.target_id,
        root_operation_id: value.root_operation_id,
        operations: value.operations.into_iter().map(node).collect(),
    }
}

fn node(value: model::ReadOperationNode) -> wire::ReadOperation {
    wire::ReadOperation {
        id: value.id,
        view_id: value.view_id,
        output_space: address_space(value.output_space) as i32,
        output_range: Some(range(value.output_range)),
        operation: Some(operation(value.operation)),
    }
}

fn input(value: model::OperationInput) -> wire::OperationInput {
    wire::OperationInput {
        operation_id: value.operation_id,
        role: value.role,
        range: Some(range(value.range)),
    }
}

fn inputs(values: Vec<model::OperationInput>) -> Vec<wire::OperationInput> {
    values.into_iter().map(input).collect()
}

fn mapped(
    value: model::NativeMappingRef,
    values: Vec<model::OperationInput>,
) -> wire::MappedInputs {
    wire::MappedInputs {
        mapping: Some(mapping(value)),
        inputs: inputs(values),
    }
}

fn backing(value: model::BackingVersionRef) -> wire::BackingVersion {
    wire::BackingVersion {
        capture: Some(capture(value.capture)),
        instance_id: value.instance_id,
        content_manifest_sha256: value.content_manifest_sha256,
        change_token: value.change_token,
    }
}

fn verification(value: model::ReadVerification) -> wire::ReadVerification {
    match value {
        model::ReadVerification::ContentDigest => wire::ReadVerification::ContentDigest,
        model::ReadVerification::NativeChecksum => wire::ReadVerification::NativeChecksum,
        model::ReadVerification::RangeCoverage => wire::ReadVerification::RangeCoverage,
    }
}

fn native_range(
    source: model::SourceCaptureRef,
    version: model::NativeMappingRef,
    selected: model::ByteRange,
    page_bytes: u64,
) -> wire::NativeRange {
    wire::NativeRange {
        capture: Some(capture(source)),
        mapping: Some(mapping(version)),
        range: Some(range(selected)),
        page_bytes,
    }
}

fn native_recovery(
    version: model::NativeMappingRef,
    direct: Option<model::OperationInput>,
    helpers: Vec<model::OperationInput>,
    method: model::NativeAlgorithmRef,
) -> wire::NativeRecovery {
    wire::NativeRecovery {
        mapping: Some(mapping(version)),
        direct: direct.map(input),
        helpers: inputs(helpers),
        algorithm: Some(algorithm(method)),
    }
}

fn native_zero(
    version: model::NativeMappingRef,
    selected: model::ByteRange,
    reason: model::NativeZeroReason,
    evidence_sha256: String,
) -> wire::NativeZero {
    let reason = match reason {
        model::NativeZeroReason::UnmappedThinBlock => wire::NativeZeroReason::UnmappedThinBlock,
    };
    wire::NativeZero {
        mapping: Some(mapping(version)),
        range: Some(range(selected)),
        reason: reason as i32,
        evidence_sha256,
    }
}

fn operation(value: model::ReadOperation) -> Operation {
    match value {
        Model::ReadBackingRange {
            backing: value,
            range: selected,
        } => Operation::ReadBackingRange(wire::ReadBackingRange {
            backing: Some(backing(value)),
            range: Some(range(selected)),
        }),
        Model::NativeRange {
            capture: source,
            mapping: value,
            range: selected,
            page_bytes,
        } => Operation::NativeRange(native_range(source, value, selected, page_bytes)),
        Model::Window {
            input: value,
            output_range,
            mapping: version,
        } => Operation::Window(wire::Window {
            input: Some(input(value)),
            output_range: Some(range(output_range)),
            mapping: version.map(mapping),
        }),
        Model::MapExtents { mapping, inputs } => Operation::MapExtents(mapped(mapping, inputs)),
        Model::Interleave { mapping, inputs } => Operation::Interleave(mapped(mapping, inputs)),
        Model::SelectReplica {
            selected,
            witness_sha256,
        } => Operation::SelectReplica(wire::SelectReplica {
            selected: Some(input(selected)),
            witness_sha256,
        }),
        Model::RecoverRange {
            helpers,
            algorithm: method,
        } => Operation::RecoverRange(wire::RecoverRange {
            helpers: inputs(helpers),
            algorithm: Some(algorithm(method)),
        }),
        Model::NativeReplicaComparison {
            mapping: version,
            copies,
            algorithm: method,
        } => Operation::NativeReplicaComparison(wire::NativeReplicaComparison {
            mapping: Some(mapping(version)),
            copies: inputs(copies),
            algorithm: Some(algorithm(method)),
        }),
        Model::NativeRecovery {
            mapping: version,
            direct,
            helpers,
            algorithm: method,
        } => Operation::NativeRecovery(native_recovery(version, direct, helpers, method)),
        Model::NativeZero {
            mapping: version,
            range: selected,
            reason,
            evidence_sha256,
        } => Operation::NativeZero(native_zero(version, selected, reason, evidence_sha256)),
        Model::ResolveReference { mapping, inputs } => {
            Operation::ResolveReference(mapped(mapping, inputs))
        }
        Model::DecodeContent {
            inputs: values,
            codec,
            transform_identity,
        } => Operation::DecodeContent(wire::DecodeContent {
            inputs: inputs(values),
            codec: Some(algorithm(codec)),
            transform_identity,
        }),
        Model::ApplyOverlay {
            ordered_layers,
            algorithm: method,
        } => Operation::ApplyOverlay(wire::ApplyOverlay {
            ordered_layers: inputs(ordered_layers),
            algorithm: Some(algorithm(method)),
        }),
        Model::LookupNamespace {
            namespace_snapshot,
            native_id,
            inputs: values,
        } => Operation::LookupNamespace(wire::LookupNamespace {
            namespace_snapshot,
            native_id,
            inputs: inputs(values),
        }),
        Model::VerifyUnit {
            input: value,
            method,
            expected_sha256,
        } => Operation::VerifyUnit(wire::VerifyUnit {
            input: Some(input(value)),
            method: verification(method) as i32,
            expected_sha256,
        }),
    }
}
