mod discovery;
mod info;
mod mapping;
mod open;

use crate::label::LvmLabel;
use crate::metadata::VolumeGroup;
use evidence_core::EvidenceReader;
use std::ops::Deref;
use std::sync::{Arc, Mutex};

pub(crate) type SharedReader = Arc<Mutex<Box<dyn EvidenceReader>>>;

pub(super) struct DiscoveredPv {
    pub(super) reader: SharedReader,
    pub(super) label: LvmLabel,
    pub(super) pv_offset: u64,
}

#[derive(Debug, Clone)]
pub struct LvInfo {
    pub name: String,
    pub uuid: String,
    pub size_bytes: u64,
    pub role: String,
    pub status: Vec<String>,
    pub visible: bool,
    pub directly_mappable: bool,
    pub unsupported_reason: Option<String>,
}

pub struct LvmPool {
    metadata: LvmPoolPlan,
    pub(crate) device_readers: Vec<SharedReader>,
}

#[derive(Clone)]
pub struct LvmPoolPlan {
    pub(crate) volume_group: Arc<VolumeGroup>,
    pv_start_offsets: Arc<Vec<(String, u64)>>,
    pub(crate) pv_data_offsets: Arc<Vec<(String, u64)>>,
    warnings: Arc<Vec<String>>,
}

impl Deref for LvmPool {
    type Target = LvmPoolPlan;

    fn deref(&self) -> &Self::Target {
        &self.metadata
    }
}

impl Deref for LvmPoolPlan {
    type Target = VolumeGroup;

    fn deref(&self) -> &Self::Target {
        &self.volume_group
    }
}

pub(crate) use info::lv_info_from_meta;
