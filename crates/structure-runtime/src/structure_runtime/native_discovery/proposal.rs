use domain::structure::{
    canonical_blake3, StorageProposal, StoragePublication, StorageSelection, VersionSelection,
};

use super::super::{native_ceph::NativeRbdPlan, RuntimeError};
use super::{NativeInputBinding, NativePlanReference};

pub(super) fn retain_readable(
    plans: &mut Vec<NativePlanReference>,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<(), RuntimeError> {
    use evidence_access::storage_pools::{open_mdraid_reader, MdRaidError, MdRaidPlanError};
    let mut verified = Vec::with_capacity(plans.len());
    for reference in plans.drain(..) {
        if let super::NativeStoragePlan::Md(plan) = &reference.plan {
            match open_mdraid_reader(plan, cancel) {
                Ok(_) => {}
                Err(MdRaidPlanError::MdRaid(
                    MdRaidError::MemberCount { .. }
                    | MdRaidError::MissingMember(_)
                    | MdRaidError::MetadataConflict(_)
                    | MdRaidError::UnsupportedState(_)
                    | MdRaidError::UnsupportedLevel(_),
                )) => continue,
                Err(error) => return Err(super::validation::md_error(error)),
            }
        }
        verified.push(reference);
    }
    *plans = verified;
    Ok(())
}

fn proposal(
    parents: &[NativeInputBinding],
    selection: &StorageSelection,
    mapping: String,
) -> StorageProposal {
    let mut captures = parents
        .iter()
        .map(|p| p.capture.clone())
        .collect::<Vec<_>>();
    captures.sort_by(|a, b| a.source.source_id.cmp(&b.source.source_id));
    let windows = captures
        .iter()
        .filter_map(|capture| {
            let source = &capture.source.source_id;
            selection
                .windows
                .get(source)
                .map(|ranges| (source.clone(), ranges.clone()))
        })
        .collect();
    StorageProposal {
        captures,
        windows,
        mapping,
    }
}

fn allows(
    version: &VersionSelection,
    build: impl FnOnce(&StorageSelection) -> Result<StorageProposal, RuntimeError>,
) -> Result<bool, RuntimeError> {
    let Some(selection) = version.storage() else {
        return Ok(matches!(version, VersionSelection::Current));
    };
    match &selection.publication {
        StoragePublication::Automatic => Ok(true),
        StoragePublication::Inspect => Ok(false),
        StoragePublication::Selected(id) => Ok(build(selection)?.id()? == *id),
    }
}

impl NativePlanReference {
    pub(super) fn proposal(&self, selection: &StorageSelection) -> StorageProposal {
        proposal(&self.parents, selection, self.fingerprint.clone())
    }

    pub(super) fn selected(&self, version: &VersionSelection) -> Result<bool, RuntimeError> {
        allows(version, |selection| Ok(self.proposal(selection)))
    }
}

impl NativeRbdPlan {
    pub(in crate::structure_runtime) fn proposal(
        &self,
        selection: &StorageSelection,
    ) -> Result<StorageProposal, RuntimeError> {
        let digest = canonical_blake3(
            "rbd-storage-proposal-v1",
            &(
                &self.ceph_scope_id,
                &self.descriptor_blake3,
                &self.replicas,
                &self.policy,
                &self.coverage,
                &self.protection,
            ),
        )?;
        Ok(proposal(&self.inputs, selection, digest))
    }

    pub(in crate::structure_runtime) fn selected(
        &self,
        version: &VersionSelection,
    ) -> Result<bool, RuntimeError> {
        allows(version, |selection| self.proposal(selection))
    }
}
