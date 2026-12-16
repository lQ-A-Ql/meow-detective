//! Evidence volume probing and enumeration.

mod gpt;
mod mbr;

pub use gpt::{
    classify_partition_type, find_first_data_partition, format_guid, parse_gpt_entries,
    parse_gpt_header, partition_type_name, read_gpt_partitions, read_gpt_table, GptHeader,
    GptPartition, GptPartitionType, GptTable, BIOS_BOOT_PARTITION_GUID,
};
pub use mbr::{
    all_ntfs, classify_mbr_partition_type, find_first_ntfs, parse_mbr_full, parse_partition_table,
    read_mbr_table, MbrPartitionClass, MbrPartitionStatus, MbrTable, PartitionEntry,
    EXTENDED_TYPES,
};
