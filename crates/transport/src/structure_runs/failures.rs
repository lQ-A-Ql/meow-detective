use super::primitives;
use crate::proto::meow::structure::{failure::v1 as wire, primitives::v1::Empty};
use domain::structure as model;

pub(super) fn target(value: &model::TargetFailure) -> wire::TargetFailure {
    use wire::target_failure::Failure;
    wire::TargetFailure {
        failure: Some(match value {
            model::TargetFailure::MissingCapabilities { capabilities } => {
                Failure::MissingCapabilities(wire::MissingCapabilities {
                    capabilities: capabilities
                        .iter()
                        .map(|value| primitives::capability(*value) as i32)
                        .collect(),
                })
            }
            model::TargetFailure::MissingEvidence { requirement } => Failure::MissingEvidence(
                match requirement {
                    model::EvidenceRequirement::Member => "member",
                    model::EvidenceRequirement::BackingVersion => "backing_version",
                    model::EvidenceRequirement::NativeVersionWitness => "native_version_witness",
                    model::EvidenceRequirement::NamespacePage => "namespace_page",
                    model::EvidenceRequirement::ReferencedContent => "referenced_content",
                    model::EvidenceRequirement::RuntimeSnapshot => "runtime_snapshot",
                    model::EvidenceRequirement::DecryptionMaterial => "decryption_material",
                }
                .into(),
            ),
            model::TargetFailure::UnsupportedFeature { capability } => {
                Failure::UnsupportedFeature(primitives::capability(*capability) as i32)
            }
            model::TargetFailure::CorruptMetadata { reason } => Failure::CorruptMetadata(
                match reason {
                    model::MetadataFailure::InvalidStructure => "invalid_structure",
                    model::MetadataFailure::InvalidChecksum => "invalid_checksum",
                    model::MetadataFailure::Truncated => "truncated",
                    model::MetadataFailure::InvalidNativeOrder => "invalid_native_order",
                    model::MetadataFailure::InconsistentReferences => "inconsistent_references",
                }
                .into(),
            ),
            model::TargetFailure::Conflicted { reason } => Failure::Conflicted(
                match reason {
                    model::ConflictReason::MemberIdentity => "member_identity",
                    model::ConflictReason::NativeVersion => "native_version",
                    model::ConflictReason::InputChanged => "input_changed",
                    model::ConflictReason::PublicationOwner => "publication_owner",
                }
                .into(),
            ),
            model::TargetFailure::Cancelled { scope } => Failure::Cancelled(
                match scope {
                    model::CancellationScope::Target => "target",
                    model::CancellationScope::Run => "run",
                    model::CancellationScope::Source => "source",
                    model::CancellationScope::Case => "case",
                }
                .into(),
            ),
            model::TargetFailure::ResourceLimit {
                resource,
                required,
                limit,
            } => Failure::ResourceLimit(wire::ResourceLimit {
                resource: resource_name(*resource).into(),
                required: *required,
                limit: *limit,
            }),
            model::TargetFailure::IoUnavailable => Failure::IoUnavailable(Empty {}),
            model::TargetFailure::DeadlineExceeded => Failure::DeadlineExceeded(Empty {}),
            model::TargetFailure::RequiredDependencyFailed => {
                Failure::RequiredDependencyFailed(Empty {})
            }
        }),
    }
}

fn resource_name(value: model::ResourceKind) -> &'static str {
    match value {
        model::ResourceKind::Bytes => "bytes",
        model::ResourceKind::Metadata => "metadata",
        model::ResourceKind::Readers => "readers",
        model::ResourceKind::Handles => "handles",
        model::ResourceKind::Workers => "workers",
        model::ResourceKind::Cpu => "cpu",
        model::ResourceKind::Catalogs => "catalogs",
        model::ResourceKind::IoDomains => "io_domains",
        model::ResourceKind::ActiveWork => "active_work",
        model::ResourceKind::DependencyDepth => "dependency_depth",
        model::ResourceKind::MappingNodes => "mapping_nodes",
        model::ResourceKind::ReadOperations => "read_operations",
        model::ResourceKind::DependencyEdges => "dependency_edges",
        model::ResourceKind::ChildViews => "child_views",
        model::ResourceKind::DerivedViews => "derived_views",
        model::ResourceKind::DiscoverySteps => "discovery_steps",
    }
}

pub(super) fn goal(value: &model::StructureGoalFailure) -> wire::GoalFailure {
    use wire::goal_failure::Failure;
    wire::GoalFailure {
        failure: Some(match value {
            model::StructureGoalFailure::MissingProducer { producer_id } => {
                Failure::MissingProducer(producer_id.clone())
            }
            model::StructureGoalFailure::UnsupportedPlatform { platform } => {
                Failure::UnsupportedPlatform(platform.clone())
            }
            model::StructureGoalFailure::UnsupportedScope => Failure::UnsupportedScope(Empty {}),
            model::StructureGoalFailure::UnsupportedGoal => Failure::UnsupportedGoal(Empty {}),
            model::StructureGoalFailure::IncompleteOutput => Failure::IncompleteOutput(Empty {}),
            model::StructureGoalFailure::Target { failure } => Failure::Target(target(failure)),
        }),
    }
}
