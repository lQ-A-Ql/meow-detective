use std::{collections::BTreeMap, path::PathBuf, sync::atomic::AtomicBool};

use domain::structure::{canonical_identity, ByteRange, ByteRangeSet, SourceRevisionRef};
use fs_lvm::mdraid::MdReadLeaf;
use fs_lvm::mdraid::MdReadOperation;
use fs_lvm::mdraid::MdReadPlan;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StorageObjectRepo;
use serde::Serialize;

use super::{
    lvm_mapping::{bind_lvm_spans, LvmMappedSpan, LvmMappedTarget},
    source_binding::bind_version_sources,
    RegisteredMappingError,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MdMemberMapping {
    pub slot: u32,
    pub requested: ByteRange,
    pub layer_view_id: String,
    pub spans: Vec<LvmMappedSpan>,
    pub thin_witness: Option<fs_lvm::read_plan::NativeThinReadWitness>,
    pub metadata_spans: Vec<LvmMappedSpan>,
    pub native_version: Option<domain::structure::NativeVersion>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisteredMdMapping {
    pub view_id: String,
    pub source: SourceRevisionRef,
    pub mapping_digest: String,
    pub native: MdReadPlan,
    pub members: Vec<MdMemberMapping>,
}

pub fn plan_registered_md_mapping(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    source: &SourceRevisionRef,
    requested: ByteRange,
    cancel: &AtomicBool,
) -> Result<RegisteredMdMapping, RegisteredMappingError> {
    plan_registered_md_mapping_cached(
        connection,
        source,
        requested,
        cancel,
        &crate::mdraid::read_plan::MdReadPlanCache::default(),
    )
}

pub(super) fn plan_registered_md_mapping_cached(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    source: &SourceRevisionRef,
    requested: ByteRange,
    cancel: &AtomicBool,
    cache: &crate::mdraid::read_plan::MdReadPlanCache,
) -> Result<RegisteredMdMapping, RegisteredMappingError> {
    source_kernel::source_runtime::check_active(cancel, None)?;
    SourceRevisionRepo::new(connection).require_current(source)?;
    let id = domain::DataSourceId(source.source_id.clone());
    let sources = DataSourceRepo::new(connection);
    if sources.source_kind(&id)? != domain::DataSourceKind::MdRaid {
        return Err(RegisteredMappingError::Unsupported);
    }
    let version = StorageObjectRepo::new(connection)
        .version_for_source(&source.case_id, &source.source_id)?
        .ok_or(RegisteredMappingError::MissingVersion)?;
    let plan = crate::mdraid::read_mdraid_descriptor(&PathBuf::from(sources.source_path(&id)?))?;
    if crate::mdraid::mdraid_array_fingerprint(&plan)? != version.mapping_digest {
        return Err(RegisteredMappingError::Changed);
    }
    let native = crate::mdraid::read_plan::plan_range(&plan, requested, cancel, cache)?;
    let leaves = collect_leaves(&native)?;
    let physical = plan
        .source_content
        .iter()
        .map(|content| {
            (
                PathBuf::from(content.source_path()),
                content.source_kind().clone(),
            )
        })
        .collect::<BTreeMap<_, _>>()
        .into_iter()
        .collect::<Vec<_>>();
    let bound = bind_version_sources(connection, &version, &physical)?;
    let mut members = Vec::with_capacity(leaves.len());
    for leaf in leaves {
        source_kernel::source_runtime::check_active(cancel, None)?;
        let member = plan
            .members
            .iter()
            .find(|member| {
                member.superblock.slot_index() == Some(leaf.slot)
                    && member.superblock.device_uuid == leaf.device_uuid
            })
            .ok_or(RegisteredMappingError::MissingInput)?;
        let range = ByteRange::new(leaf.source_offset, leaf.length)?;
        let member_mapping = member_spans(&plan, member, range, &bound, cancel)?;
        members.push(MdMemberMapping {
            slot: leaf.slot,
            requested: range,
            layer_view_id: member_mapping.layer_view_id,
            spans: member_mapping.spans,
            thin_witness: member_mapping.thin_witness,
            metadata_spans: member_mapping.metadata_spans,
            native_version: member_mapping.native_version,
        });
    }
    source_kernel::source_runtime::check_active(cancel, None)?;
    SourceRevisionRepo::new(connection).require_current(source)?;
    Ok(RegisteredMdMapping {
        view_id: super::registered_block_view_id(connection, source)?,
        source: source.clone(),
        mapping_digest: version.mapping_digest,
        native,
        members,
    })
}

fn collect_leaves(plan: &MdReadPlan) -> Result<Vec<MdReadLeaf>, RegisteredMappingError> {
    let mut leaves = BTreeMap::<(u32, [u8; 16]), Vec<ByteRange>>::new();
    for step in &plan.steps {
        let mut candidates = Vec::new();
        match &step.operation {
            MdReadOperation::Direct { input } => candidates.push(input),
            MdReadOperation::CompareReadableReplicas { copies, .. } => candidates.extend(copies),
            MdReadOperation::Parity { target, recovery } => {
                candidates.extend(target);
                candidates.extend(recovery.helpers.iter().map(|helper| &helper.input));
            }
        }
        for input in candidates {
            leaves
                .entry((input.slot, input.device_uuid))
                .or_default()
                .push(ByteRange::new(input.source_offset, input.length)?);
        }
    }
    let mut merged = Vec::new();
    for ((slot, device_uuid), ranges) in leaves {
        let ranges = ByteRangeSet::new(u64::MAX, ranges)?;
        merged.extend(ranges.ranges().iter().map(|range| MdReadLeaf {
            slot,
            device_uuid,
            source_offset: range.start(),
            length: range.length(),
        }));
    }
    Ok(merged)
}

fn member_spans(
    plan: &crate::mdraid::MdRaidArrayPlan,
    member: &crate::mdraid::MdRaidMemberPlan,
    range: ByteRange,
    bound: &BTreeMap<PathBuf, super::BoundMappingSource>,
    cancel: &AtomicBool,
) -> Result<MdMemberMapping, RegisteredMappingError> {
    match &member.origin {
        crate::mdraid::MdRaidMemberOrigin::Direct {
            source_path,
            byte_offset,
            byte_length,
            ..
        } => {
            range.validate(*byte_length)?;
            let source = bound
                .get(&PathBuf::from(source_path).canonicalize()?)
                .ok_or(RegisteredMappingError::MissingInput)?;
            let start = byte_offset
                .checked_add(range.start())
                .ok_or(RegisteredMappingError::Changed)?;
            let source_range = ByteRange::new(start, range.length())?;
            source_range.validate(source.logical_size)?;
            if !plan
                .source_content
                .iter()
                .any(|input| input.source_path() == source_path && input.permits(source_range))
            {
                return Err(RegisteredMappingError::Changed);
            }
            let slot = member
                .superblock
                .slot_index()
                .ok_or(RegisteredMappingError::MissingInput)?;
            Ok(MdMemberMapping {
                slot,
                requested: range,
                layer_view_id: canonical_identity(
                    "md-member-source-v1",
                    &(
                        &source.source,
                        byte_offset,
                        byte_length,
                        &member.superblock.device_uuid,
                        slot,
                    ),
                )?,
                spans: vec![LvmMappedSpan {
                    logical_range: range,
                    lv_path: vec![],
                    target: LvmMappedTarget::PhysicalVolume {
                        source: source.clone(),
                        pv_uuid: None,
                        source_range,
                    },
                }],
                thin_witness: None,
                metadata_spans: vec![],
                native_version: None,
            })
        }
        crate::mdraid::MdRaidMemberOrigin::Lvm { identity, .. } => {
            let native =
                crate::lvm::plan_lvm_identity_range(identity, &plan.source_content, range, cancel)?;
            let mut inputs = native
                .sources
                .iter()
                .map(|input| {
                    let source = bound
                        .get(&PathBuf::from(&input.source_path).canonicalize()?)
                        .ok_or(RegisteredMappingError::MissingInput)?;
                    Ok((&input.pv_uuid, input.offset, source))
                })
                .collect::<Result<Vec<_>, RegisteredMappingError>>()?;
            inputs.sort_by(|left, right| left.0.cmp(right.0).then(left.1.cmp(&right.1)));
            let layer = canonical_identity(
                "md-member-lv-view-v1",
                &(
                    &native.native.vg_uuid,
                    native.native.vg_seqno,
                    &native.native.lv_uuid,
                    &inputs,
                ),
            )?;
            let thin_witness = native.native.thin_witness.clone();
            let metadata_spans = match &thin_witness {
                Some(witness) => bind_lvm_spans(&witness.metadata_spans, &native.sources, bound)?,
                None => vec![],
            };
            Ok(MdMemberMapping {
                slot: member
                    .superblock
                    .slot_index()
                    .ok_or(RegisteredMappingError::MissingInput)?,
                requested: range,
                layer_view_id: layer,
                spans: bind_lvm_spans(&native.native.spans, &native.sources, bound)?,
                thin_witness,
                metadata_spans,
                native_version: Some(domain::structure::NativeVersion::LvmCommitted {
                    vg_uuid: native.native.vg_uuid.clone(),
                    seqno: native.native.vg_seqno,
                }),
            })
        }
    }
}
