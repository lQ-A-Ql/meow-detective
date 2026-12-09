//! Read-only LVM2 discovery and logical-volume readers.

mod crc;
mod error;
mod label;
mod lv_reader;
pub mod mdraid;
mod metadata;
mod pool;
mod pool_thin;
pub mod read_plan;
mod segment;
mod thin;
mod thin_plan;
mod thin_reader;

pub use crc::lvm_crc32;
pub use error::LvmError;
pub use label::{parse_pv_label, DataRegion, LvmLabel};
pub use lv_reader::LvReader;
pub use metadata::{
    parse_metadata_from_regions, select_committed_metadata, LvMeta, LvRole, PvMeta, RaidComponent,
    RaidComponentSource, SegmentArea, SegmentDependencies, SegmentMeta, SegmentType, VolumeGroup,
};
pub use pool::{LvInfo, LvmPool, LvmPoolPlan};
pub use segment::validate_direct_metadata;
pub use thin::{BlockTime, DeviceDetail, SpaceMapRoot, ThinMetadata, ThinSuperblock};
pub use thin_reader::ThinLvReader;

pub(crate) use pool::lv_info_from_meta;

use error::Result;

pub fn probe_lvm<R>(reader: &mut R, pv_offset: u64) -> Result<bool>
where
    R: std::io::Read + std::io::Seek + ?Sized,
{
    match label::parse_pv_label(reader, pv_offset) {
        Ok(_) => Ok(true),
        Err(LvmError::NotLvm) => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
#[path = "../tests/unit/lib.rs"]
mod tests;
