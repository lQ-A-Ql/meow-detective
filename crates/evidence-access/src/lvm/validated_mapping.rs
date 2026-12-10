use std::sync::{atomic::AtomicBool, Arc};

use super::{
    mapping_cache::{self, Mapping},
    plan::{LvmPlanError, LvmVolumePlan},
};
use crate::{
    datasource_service::{LvmLogicalVolumeIdentity, LvmPhysicalVolumeSource},
    source_runtime::collection_input::CollectionInput,
};

pub(super) fn volume(
    plan: &LvmVolumePlan,
    cancel: &AtomicBool,
    scope: Option<Arc<dyn evidence_core::reader::ReaderAllocationScope>>,
) -> Result<(Arc<Mapping>, usize), LvmPlanError> {
    plan.validate()?;
    plan.source_snapshot.validate()?;
    let sources = plan
        .sources
        .iter()
        .map(|source| LvmPhysicalVolumeSource {
            source_path: source.source_path.clone(),
            source_kind: Some(source.source_kind.clone()),
            pv_uuid: source.pv_uuid.clone(),
            offset: source.offset,
            pv_name: None,
        })
        .collect::<Vec<_>>();
    let metadata = mapping_cache::metadata(
        &sources,
        |source| {
            plan.sources
                .iter()
                .find(|known| {
                    known.source_path == source.source_path && known.offset == source.offset
                })
                .map(|known| known.content.clone())
                .ok_or_else(|| std::io::Error::other("LVM physical source is missing"))
        },
        cancel,
        scope,
    )?;
    let index = metadata
        .volume_index(&plan.vg_uuid, &plan.lv_uuid)
        .map_err(|_| LvmPlanError::SourceContentChanged)?;
    let selected = &metadata.logical_volumes[index];
    if metadata.seqno != plan.vg_seqno
        || selected.size_bytes != plan.logical_size
        || super::plan::segment_digest(&metadata, selected)? != plan.segment_sha256
    {
        return Err(LvmPlanError::SourceContentChanged);
    }
    metadata.validate()?;
    Ok((metadata, index))
}

pub(super) fn identity(
    identity: &LvmLogicalVolumeIdentity,
    contents: &[CollectionInput],
    cancel: &AtomicBool,
    scope: Option<Arc<dyn evidence_core::reader::ReaderAllocationScope>>,
) -> Result<(Arc<Mapping>, usize), LvmPlanError> {
    let metadata = mapping_cache::metadata(
        &identity.pv_sources,
        |source| {
            contents
                .iter()
                .find(|content| {
                    content.source_path() == source.source_path
                        && source.source_kind.as_ref() == Some(content.source_kind())
                })
                .cloned()
                .ok_or_else(|| std::io::Error::other("LVM source content is absent"))
        },
        cancel,
        scope,
    )?;
    let index = metadata.volume_index(&identity.vg_uuid, &identity.lv_uuid)?;
    metadata.validate()?;
    Ok((metadata, index))
}
