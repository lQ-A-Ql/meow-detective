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

fn object(row: StorageObjectRow) -> wire::StorageObject {
    let shared = row.inventory.shared_roots();
    let missing_slots = row.inventory.missing_slots();
    wire::StorageObject {
        sequence: row.sequence,
        current: row.current,
        history_count: row.history_count,
        version_id: row.version_id,
        object_id: row.object_id,
        kind: row.inventory.kind,
        native_id: row.inventory.native_id,
        name: row.name,
        state: row.state,
        members: row.inventory.members.into_iter().map(member).collect(),
        missing_slots,
        missing_devices: row.inventory.missing_devices.into_iter().collect(),
        fault_domain: if shared.is_empty() {
            "FAULT_DOMAIN_UNPROVEN".into()
        } else {
            "SHARED_PHYSICAL_ROOT".into()
        },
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
