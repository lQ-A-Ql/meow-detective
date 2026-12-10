use super::primitives;
use crate::proto::meow::structure::receipts::v1 as wire;
use domain::{structure as model, structure_query as query};

fn attempt(value: &model::StructureAttemptRef) -> wire::AttemptReference {
    wire::AttemptReference {
        attempt_id: value.attempt_id.clone(),
        owner: value.owner.clone(),
    }
}

fn trace(value: &model::NativeReadTraceRef) -> wire::NativeReadTraceReference {
    wire::NativeReadTraceReference {
        storage_identity_sha256: value.storage_identity_sha256.clone(),
        trace_id: value.trace_id.clone(),
        manifest_sha256: value.manifest_sha256.clone(),
        manifest_bytes: value.manifest_bytes,
        selected_plan: Some(wire::NativeReadPlanReference {
            sha256: value.selected_plan.sha256.clone(),
            root_operation_id: value.selected_plan.root_operation_id.clone(),
        }),
        event_count: value.event_count,
        plan_count: value.plan_count,
        page_count: value.page_count,
    }
}

pub(super) fn output(value: query::StructureReceipt) -> wire::StructureReceipt {
    use wire::structure_receipt::Receipt;
    wire::StructureReceipt {
        case_id: value.case_id,
        run_id: value.run_id,
        attempt_id: value.attempt_id,
        receipt: Some(match value.body {
            query::StructureReceiptBody::Range(value) => {
                Receipt::Range(Box::new(wire::VerificationReceipt {
                    id: value.id,
                    source_revision: Some(crate::binding::revision_to_proto(
                        &value.source_revision,
                    )),
                    dependency_revisions: value
                        .dependency_revisions
                        .iter()
                        .map(crate::binding::revision_to_proto)
                        .collect(),
                    scope_fingerprint: value.scope_fingerprint,
                    generation_identity: value.generation_identity,
                    target_fingerprint: value.target_fingerprint,
                    adapter_version: value.adapter_version,
                    policy_version: value.policy_version,
                    ranges: value
                        .ranges
                        .ranges()
                        .iter()
                        .map(primitives::range)
                        .collect(),
                    target_size: value.ranges.target_size(),
                    bytes_verified: value.bytes_verified,
                    output_sha256: value.output_sha256,
                    expected_sha256: value.expected_sha256,
                    verification: match value.verification {
                        model::ReadVerification::ContentDigest => "content_digest",
                        model::ReadVerification::NativeChecksum => "native_checksum",
                        model::ReadVerification::RangeCoverage => "range_coverage",
                    }
                    .into(),
                    attempt: Some(attempt(&value.attempt)),
                    native_trace: value.native_trace.as_ref().map(trace),
                }))
            }
            query::StructureReceiptBody::Snapshot(value) => {
                Receipt::Snapshot(Box::new(wire::SnapshotReceipt {
                    source_revision: Some(crate::binding::revision_to_proto(
                        &value.source_revision,
                    )),
                    dependency_revisions: value
                        .dependency_revisions
                        .iter()
                        .map(crate::binding::revision_to_proto)
                        .collect(),
                    target_id: value.target_id,
                    input_capability_ids: value.input_capability_ids.into_iter().collect(),
                    generation_identity: value.generation_identity,
                    scope_fingerprint: value.scope_fingerprint,
                    output_sha256: value.output_sha256,
                    attempt: Some(attempt(&value.attempt)),
                    verifier_id: value.verifier_id,
                    policy_version: value.policy_version,
                    id: value.id,
                }))
            }
        }),
    }
}
