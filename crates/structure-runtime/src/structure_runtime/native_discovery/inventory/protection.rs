use domain::structure::ProtectionGroup;

use super::{NativeStoragePlan, RuntimeError};

pub(super) fn groups(plan: &NativeStoragePlan) -> Result<Vec<ProtectionGroup>, RuntimeError> {
    match plan {
        NativeStoragePlan::Btrfs(pool) => Ok(pool
            .identity
            .protection
            .iter()
            .map(|group| ProtectionGroup {
                layout: group.profile.clone(),
                start: group.start,
                length: group.length,
                stripe_bytes: group.stripe_bytes,
                stride: group.stride,
                slots: group.devices.clone(),
                required: 1,
                ..Default::default()
            })
            .collect()),
        NativeStoragePlan::Md(array) => {
            let metadata = &array
                .members
                .first()
                .ok_or(RuntimeError::InvalidOutput)?
                .superblock;
            let size = array
                .min_data_size_sectors
                .checked_mul(512)
                .ok_or(RuntimeError::InvalidOutput)?;
            let slots = u64::from(array.raid_disks);
            if array.level == 10 {
                let chunk = metadata
                    .chunk_bytes()
                    .map_err(|_| RuntimeError::InvalidOutput)?;
                let (length, copies) =
                    evidence_access::storage_pools::raid10_copy_slots(metadata, size)
                        .map_err(|_| RuntimeError::InvalidOutput)?;
                let stride = copies.len() as u64 * chunk;
                return Ok(copies
                    .into_iter()
                    .enumerate()
                    .map(|(index, slots)| ProtectionGroup {
                        layout: "md_raid10".into(),
                        start: chunk * index as u64,
                        length: length - chunk * index as u64,
                        stripe_bytes: chunk,
                        stride,
                        slots,
                        required: 1,
                        ..Default::default()
                    })
                    .collect());
            }
            let required = match array.level {
                1 => 1,
                4 | 5 => array
                    .raid_disks
                    .checked_sub(1)
                    .ok_or(RuntimeError::InvalidOutput)?,
                6 => array
                    .raid_disks
                    .checked_sub(2)
                    .ok_or(RuntimeError::InvalidOutput)?,
                _ => return Ok(vec![]),
            };
            Ok(vec![ProtectionGroup {
                layout: format!("md_raid{}", array.level),
                length: if array.level == 1 {
                    size
                } else {
                    let chunk = metadata
                        .chunk_bytes()
                        .map_err(|_| RuntimeError::InvalidOutput)?;
                    (size / chunk * chunk)
                        .checked_mul(u64::from(required))
                        .ok_or(RuntimeError::InvalidOutput)?
                },
                slots: (0..slots).collect(),
                required,
                ..Default::default()
            }])
        }
        NativeStoragePlan::Lvm(_) => Ok(vec![]),
    }
}
