use super::{coverage, primitives, selectors, submission};
use crate::proto::meow::structure::{planning::v1 as wire, primitives::v1::Empty};
use domain::{structure as model, structure_query as query};

pub(super) fn stage(value: model::StructureStage) -> &'static str {
    match value {
        model::StructureStage::SourceFreeze => "source_freeze",
        model::StructureStage::BoundedDiscovery => "bounded_discovery",
        model::StructureStage::IdentityBinding => "identity_binding",
        model::StructureStage::VersionSelection => "version_selection",
        model::StructureStage::TargetPlanning => "target_planning",
        model::StructureStage::ReadVerification => "read_verification",
        model::StructureStage::AtomicPublication => "atomic_publication",
        model::StructureStage::InvestigationAnalysis => "investigation_analysis",
    }
}

fn work(value: &model::WorkIdentity) -> wire::WorkIdentity {
    use wire::ordering_requirement::Ordering;
    wire::WorkIdentity {
        operation_id: value.operation_id.clone(),
        adapter_id: value.adapter_id.clone(),
        adapter_version: value.adapter_version.clone(),
        goal_id: value.goal_id.clone(),
        input_capability_versions: value.input_capability_versions.iter().cloned().collect(),
        selector_blake3: value.selector_blake3.clone(),
        version_witness_blake3: value.version_witness_blake3.clone(),
        scope_witness_digest: value.scope_witness_digest.clone(),
        policy_version: value.policy_version.clone(),
        ordering: Some(wire::OrderingRequirement {
            ordering: Some(match &value.ordering {
                model::OrderingRequirement::Unordered => Ordering::Unordered(Empty {}),
                model::OrderingRequirement::NativeSequence {
                    domain,
                    boundary_sha256,
                } => Ordering::NativeSequence(wire::NativeSequenceOrdering {
                    domain: domain.clone(),
                    boundary_sha256: boundary_sha256.clone(),
                }),
                model::OrderingRequirement::NamespaceKey {
                    snapshot,
                    descending,
                } => Ordering::NamespaceKey(wire::NamespaceKeyOrdering {
                    snapshot: snapshot.clone(),
                    descending: *descending,
                }),
            }),
        }),
    }
}

pub(super) fn definition(value: &model::StructureBootstrapDefinition) -> wire::BootstrapDefinition {
    wire::BootstrapDefinition {
        schema_version: value.schema_version,
        input: Some(submission::intake_output(&value.input)),
        request_sha256: value.request_sha256.clone(),
        source_kind: match value.source_kind {
            model::StructureBootstrapSourceKind::RawFile => "raw_file",
            model::StructureBootstrapSourceKind::E01File => "e01_file",
            model::StructureBootstrapSourceKind::FlatVmdk => "flat_vmdk",
            model::StructureBootstrapSourceKind::VirtualDiskFile => "virtual_disk_file",
            model::StructureBootstrapSourceKind::LocalDisk => "local_disk",
            model::StructureBootstrapSourceKind::LogicalDirectory => "logical_directory",
            model::StructureBootstrapSourceKind::LogicalArchive => "logical_archive",
            model::StructureBootstrapSourceKind::AndroidSparse => "android_sparse",
            model::StructureBootstrapSourceKind::NestedRange => "nested_range",
        }
        .into(),
    }
}

pub(super) fn bootstrap(value: &model::BootstrapActivityDefinition) -> wire::BootstrapActivityPlan {
    wire::BootstrapActivityPlan {
        schema_version: value.schema_version,
        work: Some(work(&value.work)),
        stage: stage(value.stage).into(),
        bootstrap: Some(definition(&value.bootstrap)),
        input_subject_id: value.input_subject_id.clone(),
    }
}

pub(super) fn output(value: &query::ActivityPlan) -> wire::ActivityPlan {
    use wire::activity_plan::Plan;
    wire::ActivityPlan {
        plan: Some(match value {
            query::ActivityPlan::Bootstrap(value) => Plan::Bootstrap(Box::new(bootstrap(value))),
            query::ActivityPlan::Standard(value) => {
                Plan::Standard(Box::new(wire::StandardActivityPlan {
                    work: Some(work(&value.work)),
                    stage: stage(value.stage).into(),
                    scope_id: value.scope_id.clone(),
                    subject: Some(wire::ActivitySubject {
                        subject: Some(match &value.subject {
                            model::ActivitySubject::Target { selector } => {
                                wire::activity_subject::Subject::Target(selectors::output(selector))
                            }
                            model::ActivitySubject::Source { capture } => {
                                wire::activity_subject::Subject::Source(primitives::capture(
                                    capture,
                                ))
                            }
                            model::ActivitySubject::InputSet { revision } => {
                                wire::activity_subject::Subject::InputSet(wire::InputSetRevision {
                                    purpose: revision.purpose.clone(),
                                    policy_version: revision.policy_version.clone(),
                                    members: revision
                                        .members()
                                        .iter()
                                        .map(|member| wire::InputSetMember {
                                            capture: Some(primitives::capture(&member.capture)),
                                            capability_id: member.capability_id.clone(),
                                        })
                                        .collect(),
                                })
                            }
                        }),
                    }),
                    required_capabilities: value
                        .required_capabilities
                        .iter()
                        .map(|value| primitives::capability(*value) as i32)
                        .collect(),
                    requested_coverage: value.requested_coverage.as_ref().map(coverage::output),
                }))
            }
        }),
    }
}
