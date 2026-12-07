use domain::structure as model;

use crate::proto::meow::{
    common::v1 as common,
    structure::{primitives::v1 as primitives, v1 as wire},
};
use crate::CommandError;

pub fn run_state(value: model::RunState) -> wire::RunState {
    match value {
        model::RunState::Queued => wire::RunState::Queued,
        model::RunState::Running => wire::RunState::Running,
        model::RunState::Succeeded => wire::RunState::Succeeded,
        model::RunState::Partial => wire::RunState::Partial,
        model::RunState::Failed => wire::RunState::Failed,
        model::RunState::Cancelled => wire::RunState::Cancelled,
        model::RunState::Interrupted => wire::RunState::Interrupted,
    }
}

pub fn run_reference(value: model::RunReference) -> wire::RunReference {
    wire::RunReference {
        case_id: value.case_id,
        run_id: value.run_id,
        attempt_id: value.attempt_id,
        state: run_state(value.state) as i32,
    }
}

pub fn activity_state(value: model::ActivityState) -> wire::ActivityState {
    match value {
        model::ActivityState::Pending => wire::ActivityState::Pending,
        model::ActivityState::Ready => wire::ActivityState::Ready,
        model::ActivityState::Admitted => wire::ActivityState::Admitted,
        model::ActivityState::Running => wire::ActivityState::Running,
        model::ActivityState::Succeeded => wire::ActivityState::Succeeded,
        model::ActivityState::Failed => wire::ActivityState::Failed,
        model::ActivityState::Blocked => wire::ActivityState::Blocked,
        model::ActivityState::Cancelled => wire::ActivityState::Cancelled,
    }
}

pub fn target_status(value: model::TargetStatus) -> wire::TargetStatus {
    match value {
        model::TargetStatus::Verified => wire::TargetStatus::Verified,
        model::TargetStatus::Partial => wire::TargetStatus::Partial,
        model::TargetStatus::NeedsEvidence => wire::TargetStatus::NeedsEvidence,
        model::TargetStatus::UnsupportedFeature => wire::TargetStatus::UnsupportedFeature,
        model::TargetStatus::CorruptMetadata => wire::TargetStatus::CorruptMetadata,
        model::TargetStatus::Conflicted => wire::TargetStatus::Conflicted,
        model::TargetStatus::Failed => wire::TargetStatus::Failed,
        model::TargetStatus::Cancelled => wire::TargetStatus::Cancelled,
    }
}

pub(super) fn goal(value: model::StructureGoal) -> primitives::Goal {
    match value {
        model::StructureGoal::Inventory => primitives::Goal::Inventory,
        model::StructureGoal::NamespaceQuery => primitives::Goal::NamespaceQuery,
        model::StructureGoal::RangeRead => primitives::Goal::RangeRead,
        model::StructureGoal::Export => primitives::Goal::Export,
        model::StructureGoal::Analyze => primitives::Goal::Analyze,
        model::StructureGoal::EventQuery => primitives::Goal::EventQuery,
        model::StructureGoal::HistoricalQuery => primitives::Goal::HistoricalQuery,
        model::StructureGoal::DeepVerify => primitives::Goal::DeepVerify,
        model::StructureGoal::RuntimeInspection => primitives::Goal::RuntimeInspection,
    }
}

pub(super) fn goal_input(value: i32) -> Result<model::StructureGoal, CommandError> {
    Ok(
        match primitives::Goal::try_from(value).map_err(|_| super::invalid())? {
            primitives::Goal::Inventory => model::StructureGoal::Inventory,
            primitives::Goal::NamespaceQuery => model::StructureGoal::NamespaceQuery,
            primitives::Goal::RangeRead => model::StructureGoal::RangeRead,
            primitives::Goal::Export => model::StructureGoal::Export,
            primitives::Goal::Analyze => model::StructureGoal::Analyze,
            primitives::Goal::EventQuery => model::StructureGoal::EventQuery,
            primitives::Goal::HistoricalQuery => model::StructureGoal::HistoricalQuery,
            primitives::Goal::DeepVerify => model::StructureGoal::DeepVerify,
            primitives::Goal::RuntimeInspection => model::StructureGoal::RuntimeInspection,
            primitives::Goal::Unspecified => return Err(super::invalid()),
        },
    )
}

pub(super) fn capability(value: model::CapabilityKind) -> primitives::CapabilityKind {
    match value {
        model::CapabilityKind::AcquiredBytes => primitives::CapabilityKind::AcquiredBytes,
        model::CapabilityKind::ContainerMetadata => primitives::CapabilityKind::ContainerMetadata,
        model::CapabilityKind::MemberMetadata => primitives::CapabilityKind::MemberMetadata,
        model::CapabilityKind::BlockRange => primitives::CapabilityKind::BlockRange,
        model::CapabilityKind::DeviceSet => primitives::CapabilityKind::DeviceSet,
        model::CapabilityKind::CommittedTree => primitives::CapabilityKind::CommittedTree,
        model::CapabilityKind::Namespace => primitives::CapabilityKind::Namespace,
        model::CapabilityKind::FileRange => primitives::CapabilityKind::FileRange,
        model::CapabilityKind::ObjectInventory => primitives::CapabilityKind::ObjectInventory,
        model::CapabilityKind::ObjectRange => primitives::CapabilityKind::ObjectRange,
        model::CapabilityKind::KvInventory => primitives::CapabilityKind::KvInventory,
        model::CapabilityKind::KeyRange => primitives::CapabilityKind::KeyRange,
        model::CapabilityKind::LogFrames => primitives::CapabilityKind::LogFrames,
        model::CapabilityKind::EventRange => primitives::CapabilityKind::EventRange,
        model::CapabilityKind::ResourceRecords => primitives::CapabilityKind::ResourceRecords,
        model::CapabilityKind::RuntimeState => primitives::CapabilityKind::RuntimeState,
    }
}

pub(super) fn range(value: &model::ByteRange) -> primitives::ByteRange {
    primitives::ByteRange {
        start: value.start(),
        length: value.length(),
    }
}

pub(super) fn range_input(value: primitives::ByteRange) -> Result<model::ByteRange, CommandError> {
    model::ByteRange::new(value.start, value.length).map_err(|_| super::invalid())
}

pub(super) fn boundary(value: &model::VersionBoundary) -> primitives::VersionBoundary {
    primitives::VersionBoundary {
        adapter_id: value.adapter_id.clone(),
        native_kind: value.native_kind.clone(),
        native_value: value.native_value.clone(),
        witness_sha256: value.witness_sha256.clone(),
    }
}

pub(super) fn boundary_input(
    value: primitives::VersionBoundary,
) -> Result<model::VersionBoundary, CommandError> {
    model::VersionBoundary::new(
        value.adapter_id,
        value.native_kind,
        value.native_value,
        value.witness_sha256,
    )
    .map_err(|_| super::invalid())
}

pub(super) fn capture(value: &model::SourceCaptureRef) -> common::SourceCaptureRef {
    common::SourceCaptureRef {
        source: Some(crate::binding::revision_to_proto(&value.source)),
        acquisition_id: value.acquisition_id.0.clone(),
    }
}

pub(super) fn capture_input(
    value: common::SourceCaptureRef,
) -> Result<model::SourceCaptureRef, CommandError> {
    let source = super::required(value.source, "source")?;
    let result = model::SourceCaptureRef {
        source: model::SourceRevisionRef {
            case_id: source.case_id,
            source_id: source.source_id,
            revision: source.revision,
        },
        acquisition_id: model::AcquisitionId::new(value.acquisition_id)
            .map_err(|_| super::invalid())?,
    };
    result.validate().map_err(|_| super::invalid())?;
    Ok(result)
}
