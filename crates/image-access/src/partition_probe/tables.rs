use evidence_core::volume as gpt;
use evidence_core::volume as mbr;
use std::io::{Read, Seek, SeekFrom};

pub struct PartitionTables {
    pub mbr: mbr::MbrTable,
    pub gpt: Option<gpt::GptTable>,
}

#[cfg(test)]
#[path = "../../tests/unit/partition_tables.rs"]
mod tests;

impl PartitionTables {
    pub fn read<R: Read + Seek>(reader: &mut R) -> std::io::Result<Self> {
        let mbr = mbr::read_mbr_table(reader)?;
        let length = reader.seek(SeekFrom::End(0))?;
        let gpt = gpt::read_gpt_table(reader, length)?;
        Ok(Self { mbr, gpt })
    }

    pub fn boot_firmware(&self) -> Option<&'static str> {
        if let Some(table) = &self.gpt {
            if self.mbr.boot_code_present
                && table
                    .partitions
                    .iter()
                    .any(|partition| partition.type_guid == gpt::BIOS_BOOT_PARTITION_GUID)
            {
                return Some("bios");
            }
            return table
                .partitions
                .iter()
                .any(|partition| {
                    gpt::classify_partition_type(&partition.type_guid)
                        == gpt::GptPartitionType::EfiSystem
                })
                .then_some("efi");
        }
        (self.mbr.boot_code_present && !self.mbr.partitions.is_empty()).then_some("bios")
    }
}
