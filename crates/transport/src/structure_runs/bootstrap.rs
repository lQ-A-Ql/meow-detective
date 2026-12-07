use super::{failures, planning, primitives};
use crate::proto::meow::structure::bootstrap::v1 as wire;
use domain::structure as model;

pub(super) fn output(value: &model::StructureBootstrapResult) -> wire::BootstrapResult {
    use wire::bootstrap_result::Result;
    wire::BootstrapResult {
        result: Some(match value {
            model::StructureBootstrapResult::Frozen { receipt } => {
                Result::Frozen(wire::FrozenReceipt {
                    id: receipt.id.clone(),
                    definition: Some(planning::definition(&receipt.definition)),
                    capture: Some(primitives::capture(&receipt.capture)),
                    owner_id: receipt.owner_id.clone(),
                    logical: Some(wire::LogicalIdentity {
                        logical_size: receipt.logical.logical_size,
                        logical_sha256: receipt.logical.logical_sha256.clone(),
                        verified_ranges: receipt
                            .logical
                            .verified_ranges
                            .ranges()
                            .iter()
                            .map(primitives::range)
                            .collect(),
                    }),
                    physical: Some(wire::PhysicalIdentity {
                        metadata_identity: receipt.physical.metadata_identity.clone(),
                        content_manifest_sha256: receipt.physical.content_manifest_sha256.clone(),
                        members: receipt
                            .physical
                            .members
                            .iter()
                            .map(|value| wire::PhysicalMember {
                                member_index: value.member_index,
                                byte_length: value.byte_length,
                                sha256: value.sha256.clone(),
                            })
                            .collect(),
                    }),
                })
            }
            model::StructureBootstrapResult::Observed { receipt } => {
                Result::Observed(wire::ObservationReceipt {
                    id: receipt.id.clone(),
                    definition: Some(planning::definition(&receipt.definition)),
                    capture: Some(primitives::capture(&receipt.capture)),
                    owner_id: receipt.owner_id.clone(),
                    content: Some(content(&receipt.content)),
                })
            }
            model::StructureBootstrapResult::Failed {
                definition,
                failure,
            } => Result::Failed(wire::BootstrapFailure {
                definition: Some(planning::definition(definition)),
                failure: Some(failures::target(failure)),
            }),
        }),
    }
}

fn content(value: &model::SourceRevisionContent) -> wire::SourceRevisionContent {
    wire::SourceRevisionContent {
        acquisition_id: value.acquisition_id.0.clone(),
        logical_size: value.logical_size,
        metadata_identity: value.metadata_identity.clone(),
        metadata_identity_status: value.metadata_identity_status.as_str().into(),
        logical_sha256: value.logical_sha256.clone(),
        logical_sha256_status: value.logical_sha256_status.as_str().into(),
        container_sha256: value.container_sha256.clone(),
        container_sha256_status: value.container_sha256_status.as_str().into(),
        consistency: value.consistency.as_str().into(),
    }
}
