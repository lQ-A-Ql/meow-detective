use std::sync::atomic::{AtomicBool, Ordering};

use evidence_core::EvidenceReader;

use super::{BtrfsPoolMember, BtrfsPoolPlan, BtrfsSourceError};

pub fn open_filesystem(
    plan: &BtrfsPoolPlan,
    cancel: &AtomicBool,
) -> Result<fs_btrfs::BtrfsReader, BtrfsSourceError> {
    plan.validate()?;
    let (filesystem, identity) = mount(&plan.members, cancel)?;
    if identity != plan.identity {
        return Err(BtrfsSourceError::Identity);
    }
    Ok(filesystem)
}

pub(super) fn mount(
    members: &[BtrfsPoolMember],
    cancel: &AtomicBool,
) -> Result<(fs_btrfs::BtrfsReader, fs_btrfs::BtrfsPoolIdentity), BtrfsSourceError> {
    let mut readers = Vec::with_capacity(members.len());
    for member in members {
        if cancel.load(Ordering::Acquire) {
            return Err(BtrfsSourceError::Cancelled);
        }
        let reader = member.content.open_verified(cancel, None)?;
        let window = evidence_core::reader::PartitionWindowReader::new(
            reader,
            member.offset,
            Some(member.length),
        )?;
        readers.push((Box::new(window) as Box<dyn EvidenceReader>, 0));
    }
    Ok(fs_btrfs::BtrfsReader::open_pool(readers)?)
}
