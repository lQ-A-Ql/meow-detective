use std::{collections::BTreeMap, sync::atomic::AtomicBool};

use super::{BtrfsPoolMember, BtrfsPoolPlan, BtrfsSourceError, ADAPTER_VERSION, POLICY_VERSION};
use crate::{
    datasource_service::{ImageFilesystemKind, ImageFilesystemProbe, LvmDiscoverySource},
    source_runtime::collection_input::CollectionInput,
};

pub fn discover(
    sources: &[LvmDiscoverySource],
    probes: &mut [ImageFilesystemProbe],
    content: impl Fn(&LvmDiscoverySource) -> Result<CollectionInput, BtrfsSourceError>,
    cancel: &AtomicBool,
) -> Result<Vec<BtrfsPoolPlan>, BtrfsSourceError> {
    let mut groups = BTreeMap::<String, Vec<BtrfsPoolMember>>::new();
    for (source, probe) in sources.iter().zip(probes.iter_mut()) {
        let mut pooled = Vec::new();
        for (index, candidate) in probe.candidates.iter().enumerate() {
            if candidate.kind != ImageFilesystemKind::Btrfs {
                continue;
            }
            let input = content(source)?;
            let identity =
                fs_btrfs::inspect_device(input.open_verified(cancel, None)?, candidate.offset)?;
            if identity.device_count < 2 {
                continue;
            }
            let member = BtrfsPoolMember {
                offset: candidate.offset,
                length: candidate.length.unwrap_or(identity.device_size),
                identity: identity.clone(),
                content: input,
            };
            groups.entry(identity.fsid).or_default().push(member);
            pooled.push(index);
        }
        for index in pooled.into_iter().rev() {
            probe.candidates.remove(index);
        }
    }
    groups
        .into_values()
        .map(|mut members| {
            members.sort_by_key(|member| member.identity.devid);
            let (_, identity) = super::reader::mount(&members, cancel, None)?;
            let plan = BtrfsPoolPlan {
                adapter_version: ADAPTER_VERSION.into(),
                policy_version: POLICY_VERSION.into(),
                identity,
                members,
            };
            plan.validate()?;
            Ok(plan)
        })
        .collect()
}
