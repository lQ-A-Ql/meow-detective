use domain::structure::{StorageMember, StorageObjectPage, StorageObjectRow};
use prost::Message;

use super::{wire, CommandError};

fn member(input: StorageMember) -> wire::StorageInput {
    wire::StorageInput {
        source_id: input.source.source_id,
        revision: input.source.revision,
        device_id: input.device_id,
        role: input.role,
        slot: input.slot,
        start: input.range.map(|range| range.start()),
        length: input.range.map(|range| range.length()),
        native_version: input.native_version,
        root_ids: input
            .roots
            .into_iter()
            .map(|root| root.capture.source.source_id)
            .collect(),
    }
}

fn object(mut row: StorageObjectRow) -> wire::StorageObject {
    let missing_slots = row.inventory.missing_slots();
    let mut shared = if row.inventory.protection.is_empty() {
        row.inventory.shared_roots()
    } else {
        Default::default()
    };
    let protection = std::mem::take(&mut row.inventory.protection)
        .into_iter()
        .map(|group| {
            let assessment = row.inventory.assess(&group);
            shared.extend(assessment.shared_roots.iter().cloned());
            wire::ProtectionGroup {
                layout: group.layout,
                start: group.start,
                length: group.length,
                stripe_bytes: group.stripe_bytes,
                stride: group.stride,
                slots: group.slots,
                required: group.required,
                available: assessment.available,
                shared_roots: assessment.shared_roots.into_iter().collect(),
                lost_on_failure: assessment.lost_on_failure.into_iter().collect(),
                shared_placement: assessment.shared_placement.into_iter().collect(),
                epoch: group.epoch,
                pg: group.pg,
                placement_level: group.placement_level,
                placement_domains: group.placement_domains,
            }
        })
        .collect::<Vec<_>>();
    let mut reasons = Vec::new();
    if !shared.is_empty() {
        reasons.push("SHARED_PHYSICAL_ROOT".to_owned());
    }
    if protection
        .iter()
        .any(|group| !group.shared_placement.is_empty())
    {
        reasons.push("PLACEMENT_DOMAIN_SHARED".into());
    }
    let status = if reasons.is_empty() {
        "UNKNOWN"
    } else {
        "DEGRADED"
    };
    // Distinct captures and distinct CRUSH buckets cannot prove distinct media.
    reasons.push("FAULT_DOMAIN_UNPROVEN".into());
    wire::StorageObject {
        sequence: row.sequence,
        current: row.current,
        history_count: row.history_count,
        version_id: row.version_id,
        object_id: row.object_id,
        name: format!("{} {}", row.inventory.kind, row.inventory.native_id),
        kind: row.inventory.kind,
        native_id: row.inventory.native_id,
        state: row.state,
        members: row.inventory.members.into_iter().map(member).collect(),
        missing_slots,
        missing_devices: row.inventory.missing_devices.into_iter().collect(),
        protection,
        fault_status: status.into(),
        fault_reasons: reasons,
        shared_roots: shared.into_iter().collect(),
        publication_sources: row.publication_sources,
        evidence_ids: row.evidence_ids,
    }
}

pub fn storage_response(result: Result<StorageObjectPage, CommandError>) -> Vec<u8> {
    use wire::list_storage_objects_response::Result;
    wire::ListStorageObjectsResponse {
        result: Some(match result {
            Ok(page) => Result::Value(wire::StorageObjectPage {
                objects: page.objects.into_iter().map(object).collect(),
                next_sequence: page.next_sequence,
            }),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}
