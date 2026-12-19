use std::{
    collections::{btree_map::Entry, BTreeMap},
    io,
    path::Path,
    sync::atomic::AtomicBool,
};

use evidence_core::{RawImageOpenPlan, RawImageReader};
use source_kernel::resources::{ResourcePermit, ResourcePool};

use super::super::snapshot::SourceSnapshot;

pub(super) fn open(
    path: &Path,
    cancel: &AtomicBool,
    pool: &ResourcePool,
) -> io::Result<(RawImageOpenPlan, SourceSnapshot, Vec<ResourcePermit>)> {
    let acquire =
        |bytes, metadata, handles| super::admit_open(pool, cancel, bytes, metadata, handles);
    // Header probes and snapshots open at most one extra file beyond the
    // backing handles retained by the reader being assembled.
    let _probe_handle = acquire(0, 0, 1)?;
    let mut metadata = Vec::new();
    let mut members = BTreeMap::<_, (SourceSnapshot, ResourcePermit)>::new();
    let mut backing_handles = Vec::new();
    let plan = RawImageReader::open_with_admission(
        path,
        &mut |member| {
            backing_handles.push(acquire(0, 0, 1)?);
            match members.entry(member.canonicalize()?) {
                Entry::Occupied(entry) => entry.get().0.validate(),
                Entry::Vacant(entry) => {
                    let bytes = 8192 + entry.key().as_os_str().len() as u64 * 8;
                    let permit = acquire(bytes, bytes, 0)?;
                    let snapshot = SourceSnapshot::capture(std::slice::from_ref(entry.key()))?;
                    entry.insert((snapshot, permit));
                    Ok(())
                }
            }
        },
        &mut |bytes, retained| {
            if retained {
                metadata.push(acquire(bytes, bytes, 0)?);
                Ok(None)
            } else {
                Ok(Some(Box::new(acquire(bytes, 0, 0)?)))
            }
        },
    )?
    .into_open_plan();
    let mut snapshots = Vec::with_capacity(members.len());
    for (snapshot, permit) in members.into_values() {
        snapshots.push(snapshot);
        metadata.push(permit);
    }
    let snapshot = SourceSnapshot::merged(&snapshots);
    snapshot.validate()?;
    Ok((plan, snapshot, metadata))
}
