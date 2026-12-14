//! Verify source integrity and build the read-only guest parent view.
use super::EmulationPlanError;
use domain::emulation::DerivedNtfsDisk as DerivedNtfsDiskDto;
use evidence_block::BlockProvider;
use evidence_emulation::{NtfsBootDisk, ParentIdentity, SourceVolumeMapping};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub struct PreparedEmulationParent {
    pub provider: Arc<dyn BlockProvider>,
    pub identity: ParentIdentity,
    pub source_volume: Option<SourceVolumeMapping>,
    pub derived_ntfs: Option<DerivedNtfsDiskDto>,
}

pub(super) fn prepare_parent_layout(
    mut parent: PreparedEmulationParent,
    geometry: Option<&domain::emulation::DirectNtfsVolume>,
    recovery_media_available: bool,
) -> Result<PreparedEmulationParent, EmulationPlanError> {
    if let Some(volume) = geometry {
        if !recovery_media_available {
            return Err(EmulationPlanError::DirectVolumeRecoveryRequired);
        }
        let length = volume
            .verified_extent_bytes
            .ok_or(EmulationPlanError::DirectVolumeRecoveryRequired)?;
        if volume.bytes_per_sector != 512
            || length == 0
            || length / 512 > u64::from(u32::MAX) - 2048
        {
            return Err(EmulationPlanError::Unsupported(
                "derived NTFS boot disks require a verified 512-byte MBR-sized volume".into(),
            ));
        }
        let digest = *parent.identity.sha256();
        let signature = u32::from_le_bytes(
            digest[..4]
                .try_into()
                .expect("parent identity always contains four signature bytes"),
        )
        .max(1);
        let selected = NtfsBootDisk::new(parent.provider.clone(), length, signature)?;
        let mapping = selected.mapping();
        parent.derived_ntfs = Some(DerivedNtfsDiskDto {
            layout_version: 1,
            source_media_bytes: mapping.source_media_length,
            source_volume_offset: 0,
            source_volume_bytes: mapping.source_volume_length,
            source_volume_serial: volume.volume_serial.clone(),
            guest_partition_index: 1,
            guest_partition_offset: mapping.guest_volume_offset,
            guest_disk_bytes: mapping.guest_length()?,
            generated_disk_signature: signature,
            source_hidden_sectors: mapping.original_hidden_sectors,
            guest_hidden_sectors: (mapping.guest_volume_offset / 512) as u32,
            generated_mbr_sha256: hex::encode(Sha256::digest(selected.mbr())),
            boot_repair_required: true,
        });
        parent.source_volume = Some(mapping);
        parent.identity = ParentIdentity::new(selected.len(), digest)?;
        parent.provider = Arc::new(selected);
    }
    Ok(parent)
}
