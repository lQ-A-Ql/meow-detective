//! Project source-local partition identities into the public summary contract.
use crate::partition_query_service::PartitionRecord;
use transport::dto::DataSourcePartitionDto;

pub(super) fn summaries(
    records: &[PartitionRecord],
) -> (Vec<DataSourcePartitionDto>, Option<String>) {
    let partitions = records
        .iter()
        .map(|item| DataSourcePartitionDto {
            index: item.partition_index,
            name: item.name.clone(),
            kind_label: item.kind_label.clone(),
            status: item.status.clone(),
            offset: item.offset,
            length: item.length,
            type_guid: item.type_guid.clone(),
            gpt_partition_uuid: item.gpt_partition_uuid.clone(),
            filesystem_uuid: item.filesystem_uuid.clone(),
            filesystem: item.filesystem.clone(),
            unlock_hint: item.unlock_hint.clone(),
        })
        .collect();
    let disk_guid = records.iter().find_map(|item| item.gpt_disk_guid.clone());
    (partitions, disk_guid)
}
