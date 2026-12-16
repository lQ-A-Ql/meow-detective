use super::emulation_boot_binding::{inspect_assets, BootVolume};
use super::EmulationPlanError;
use evidence_core::{EvidenceReader, FileSystemReader};
use source_kernel::partition_probe::detect_image_filesystem_from_tables;
use source_kernel::partition_probe::PartitionTables;
use std::io::{Seek, SeekFrom};

#[derive(Default)]
pub(super) struct BootInventory {
    pub boot_candidates: Vec<(String, String)>,
    pub volumes: Vec<BootVolume>,
    pub boot_configuration: bool,
    pub needs_efi_fallback: bool,
    efi_loader_count: usize,
}

impl BootInventory {
    pub fn inspect_disk(
        &mut self,
        mut open: impl FnMut() -> Result<Box<dyn EvidenceReader>, EmulationPlanError>,
    ) -> Result<Option<String>, EmulationPlanError> {
        let mut reader = open()?;
        let efi_before = self.efi_loader_count;
        let tables = PartitionTables::read(&mut reader)?;
        let firmware = tables.boot_firmware().map(str::to_string);
        let probe = detect_image_filesystem_from_tables(&mut reader, &tables)
            .map_err(|error| EmulationPlanError::Reader(error.to_string()))?;
        self.inspect_candidates(&probe, open)?;
        if firmware.as_deref() == Some("efi") && self.efi_loader_count == efi_before {
            return Ok(None);
        }
        Ok(firmware)
    }

    pub fn inspect_filesystems(
        &mut self,
        mut open: impl FnMut() -> Result<Box<dyn EvidenceReader>, EmulationPlanError>,
    ) -> Result<(), EmulationPlanError> {
        let mut reader = open()?;
        reader.seek(SeekFrom::Start(0))?;
        let probe = evidence_access::datasource_service::detect_image_filesystem(&mut reader)
            .map_err(|error| EmulationPlanError::Reader(error.to_string()))?;
        self.inspect_candidates(&probe, open)
    }

    fn inspect_candidates(
        &mut self,
        probe: &source_kernel::partition_probe::ImageFilesystemProbe,
        mut open: impl FnMut() -> Result<Box<dyn EvidenceReader>, EmulationPlanError>,
    ) -> Result<(), EmulationPlanError> {
        if probe.candidates.len() > 64 {
            return Err(EmulationPlanError::Unsupported(
                "boot partition count exceeds 64".into(),
            ));
        }
        for candidate in &probe.candidates {
            // LVM is interpreted once through the selected registered volume.
            if matches!(
                candidate.kind,
                evidence_access::datasource_service::ImageFilesystemKind::LvmPool
            ) {
                continue;
            }
            let fs = evidence_access::file_service::open_source_filesystem(open()?, candidate)
                .map_err(|error| EmulationPlanError::Reader(error.to_string()))?;
            let partition = probe
                .partitions
                .iter()
                .find(|record| record.offset == candidate.offset);
            let volume = BootVolume {
                filesystem_uuid: partition.and_then(|record| record.filesystem_uuid.clone()),
                partition_uuid: partition.and_then(|record| record.gpt_partition_uuid.clone()),
                lvm: candidate
                    .lvm_identity
                    .as_ref()
                    .map(|identity| (identity.vg_name.clone(), identity.lv_name.clone())),
                assets: inspect_assets(fs.as_ref(), "")?,
            };
            self.volumes.push(volume);
            self.inspect_fs(fs.as_ref())?;
        }
        Ok(())
    }

    fn inspect_fs(&mut self, fs: &dyn FileSystemReader) -> Result<(), EmulationPlanError> {
        for path in [
            "boot/grub/grub.cfg",
            "boot/grub2/grub.cfg",
            "grub/grub.cfg",
            "grub2/grub.cfg",
            "loader/loader.conf",
        ] {
            self.boot_configuration |= file_present(fs, path)?;
        }
        let fallback = file_present(fs, "EFI/BOOT/BOOTX64.EFI")?;
        let directories = match fs.list_children("EFI") {
            Ok(directories) => directories,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(EmulationPlanError::SourceMetadata(error)),
        };
        let mut vendor = false;
        for node in directories.into_iter().filter(|node| node.is_dir) {
            for name in ["shimx64.efi", "grubx64.efi", "systemd-bootx64.efi"] {
                vendor |= file_present(fs, &format!("EFI/{}/{name}", node.name))?;
            }
        }
        self.needs_efi_fallback |= vendor && !fallback;
        self.efi_loader_count += usize::from(vendor || fallback);
        Ok(())
    }
}

fn file_present(fs: &dyn FileSystemReader, path: &str) -> Result<bool, EmulationPlanError> {
    match fs.open_file(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(EmulationPlanError::SourceMetadata(error)),
    }
}

#[cfg(test)]
#[path = "../../tests/unit/emulation_plan/emulation_boot_inventory.rs"]
mod tests;
