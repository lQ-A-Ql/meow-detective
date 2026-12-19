use std::collections::{BTreeMap, BTreeSet};

use domain::analysis_query::{
    LinuxDerivedSourceSummaryDto, LinuxMdRaidArrayDto, LinuxMdRaidMemberDto,
};
use domain::{DataSource, DataSourceKind};

use super::Result;

pub(super) fn load_persisted_arrays(
    derived: &[LinuxDerivedSourceSummaryDto],
    sources: &BTreeMap<String, DataSource>,
) -> Result<Vec<LinuxMdRaidArrayDto>> {
    let ids = derived
        .iter()
        .map(|source| source.data_source_id.as_str())
        .collect::<BTreeSet<_>>();
    sources
        .values()
        .filter(|source| {
            source.kind == DataSourceKind::MdRaid && ids.contains(source.id.0.as_str())
        })
        .map(|source| {
            let payload = std::fs::read(&source.source_path)?;
            let plan: evidence_access::storage_pools::MdRaidArrayPlan =
                serde_json::from_slice(&payload)?;
            Ok(LinuxMdRaidArrayDto {
                array_uuid: hex::encode(plan.array_uuid),
                name: plan.name,
                level: plan.level,
                layout: plan.layout,
                chunk_sectors: plan.chunk_sectors,
                raid_disks: plan.raid_disks,
                min_data_size_sectors: plan.min_data_size_sectors,
                capacity_mismatch: plan.capacity_mismatch,
                filesystem: "candidate".to_string(),
                members: plan
                    .members
                    .into_iter()
                    .map(|member| LinuxMdRaidMemberDto {
                        dev_number: member.superblock.dev_number,
                        vg_name: member.origin.vg_name(),
                        lv_name: member.origin.lv_name(),
                        data_offset_sectors: member.superblock.data_offset_sectors,
                        data_size_sectors: member.superblock.data_size_sectors,
                        super_offset_sectors: member.superblock.super_offset_sectors,
                    })
                    .collect(),
            })
        })
        .collect()
}
