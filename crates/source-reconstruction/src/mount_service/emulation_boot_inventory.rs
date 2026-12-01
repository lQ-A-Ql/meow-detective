use super::{emulation_linux_controller::LinuxControllerEvidence, MountServiceError};
use evidence_core::{EvidenceReader, FileSystemReader};
use std::io::{Read, Seek, SeekFrom};

#[derive(Default)]
pub(super) struct BootInventory {
    pub boot_candidates: Vec<(String, String)>,
    pub kernel_pair: bool,
    pub boot_configuration: bool,
    pub needs_efi_fallback: bool,
    pub controllers: LinuxControllerEvidence,
    efi_loader_count: usize,
}

impl BootInventory {
    pub fn inspect_disk(
        &mut self,
        mut open: impl FnMut() -> Result<Box<dyn EvidenceReader>, MountServiceError>,
    ) -> Result<Option<String>, MountServiceError> {
        let mut reader = open()?;
        let efi_before = self.efi_loader_count;
        let mut sector = [0; 512];
        reader.seek(SeekFrom::Start(0))?;
        reader.read_exact(&mut sector)?;
        let mbr_code = sector[..440].iter().any(|byte| *byte != 0) && sector[510..] == [0x55, 0xaa];
        let mbr_partitions = evidence_core::volume::mbr::parse_mbr_full(&mut reader)?;
        let mut firmware = None;
        let length = reader.info().size;
        if let Some(partitions) =
            evidence_core::volume::gpt::read_gpt_partitions(reader.as_mut(), length)?
        {
            for partition in partitions {
                if partition.type_guid == evidence_core::volume::gpt::BIOS_BOOT_PARTITION_GUID
                    && mbr_code
                {
                    firmware = Some("bios".into());
                }
                if evidence_core::volume::gpt::classify_partition_type(&partition.type_guid)
                    == evidence_core::volume::gpt::GptPartitionType::EfiSystem
                    && firmware.is_none()
                {
                    firmware = Some("efi".into());
                }
            }
        } else if mbr_code && !mbr_partitions.is_empty() {
            firmware = Some("bios".into());
        }
        self.inspect_filesystems(open)?;
        if firmware.as_deref() == Some("efi") && self.efi_loader_count == efi_before {
            return Ok(None);
        }
        Ok(firmware)
    }

    pub fn inspect_filesystems(
        &mut self,
        mut open: impl FnMut() -> Result<Box<dyn EvidenceReader>, MountServiceError>,
    ) -> Result<(), MountServiceError> {
        let mut reader = open()?;
        reader.seek(SeekFrom::Start(0))?;
        let probe = evidence_access::datasource_service::detect_image_filesystem(&mut reader)
            .map_err(|error| MountServiceError::Reader(error.to_string()))?;
        if probe.candidates.len() > 64 {
            return Err(MountServiceError::Unsupported(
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
                .map_err(|error| MountServiceError::Reader(error.to_string()))?;
            self.inspect_fs(fs.as_ref());
        }
        Ok(())
    }

    fn inspect_fs(&mut self, fs: &dyn FileSystemReader) {
        for directory in ["boot", ""] {
            let children = fs.list_children(directory).unwrap_or_default();
            for kernel in children.iter().filter(|node| {
                !node.is_dir
                    && node.size > 0
                    && (node.name.starts_with("vmlinuz-") || node.name.starts_with("bzImage-"))
            }) {
                let version = kernel
                    .name
                    .split_once('-')
                    .map_or("", |(_, version)| version);
                self.kernel_pair |= children.iter().any(|node| {
                    !node.is_dir
                        && node.size > 0
                        && (node.name == format!("initrd.img-{version}")
                            || node.name == format!("initramfs-{version}.img"))
                });
            }
        }
        self.boot_configuration |= [
            "boot/grub/grub.cfg",
            "boot/grub2/grub.cfg",
            "grub/grub.cfg",
            "grub2/grub.cfg",
            "loader/loader.conf",
        ]
        .iter()
        .any(|path| fs.open_file(path).is_ok());
        let fallback = fs.open_file("EFI/BOOT/BOOTX64.EFI").is_ok();
        let vendor = fs
            .list_children("EFI")
            .unwrap_or_default()
            .into_iter()
            .any(|node| {
                node.is_dir
                    && ["shimx64.efi", "grubx64.efi", "systemd-bootx64.efi"]
                        .iter()
                        .any(|name| fs.open_file(&format!("EFI/{}/{name}", node.name)).is_ok())
            });
        self.needs_efi_fallback |= vendor && !fallback;
        self.efi_loader_count += usize::from(vendor || fallback);
        self.controllers
            .merge(super::emulation_linux_controller::inspect_filesystem(fs));
    }
}

#[cfg(test)]
#[path = "../../tests/unit/mount_service/emulation_boot_inventory.rs"]
mod tests;
