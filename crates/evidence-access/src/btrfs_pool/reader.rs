use std::sync::atomic::{AtomicBool, Ordering};

use evidence_core::EvidenceReader;

use super::{BtrfsPoolMember, BtrfsPoolPlan, BtrfsSourceError};

pub fn open_filesystem(
    plan: &BtrfsPoolPlan,
    cancel: &AtomicBool,
) -> Result<fs_btrfs::BtrfsReader, BtrfsSourceError> {
    plan.validate()?;
    let (filesystem, identity) = mount(&plan.members, cancel, None)?;
    if identity != plan.identity {
        return Err(BtrfsSourceError::Identity);
    }
    Ok(filesystem)
}

pub(super) fn mount(
    members: &[BtrfsPoolMember],
    cancel: &AtomicBool,
    observations: Option<(
        &std::collections::BTreeMap<
            std::path::PathBuf,
            crate::structure_access::BoundMappingSource,
        >,
        &evidence_core::reader::NativeReadLog,
    )>,
) -> Result<(fs_btrfs::BtrfsReader, fs_btrfs::BtrfsPoolIdentity), BtrfsSourceError> {
    let mut readers = Vec::with_capacity(members.len());
    for member in members {
        if cancel.load(Ordering::Acquire) {
            return Err(BtrfsSourceError::Cancelled);
        }
        let mut reader = member.content.open_verified(cancel, None)?;
        if let Some((bindings, log)) = observations {
            let path = std::path::Path::new(member.content.source_path()).canonicalize()?;
            let binding = bindings.get(&path).ok_or(BtrfsSourceError::Identity)?;
            reader = log.wrap(
                reader,
                binding.source.clone(),
                format!("btrfs:{}:{}", member.identity.fsid, member.identity.devid,),
            );
        }
        let window = evidence_core::reader::PartitionWindowReader::new(
            reader,
            member.offset,
            Some(member.length),
        )?;
        readers.push((Box::new(window) as Box<dyn EvidenceReader>, 0));
    }
    Ok(fs_btrfs::BtrfsReader::open_pool(readers)?)
}
