use domain::DataSourceKind;
use std::path::PathBuf;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum DataSourceError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Database error: {0}")]
    Db(#[from] persistence_sqlite::DbError),
    #[error("Evidence error: {0}")]
    Evidence(String),
    #[error("Unsupported data source platform: {0}")]
    UnsupportedPlatform(String),
    #[error("Unsupported filesystem type: {0}")]
    UnsupportedFilesystem(String),
    #[error("Ceph BlueStore OSD block device requires the metadata-only import workflow")]
    UnsupportedCephBlueStore,
    #[error("Ceph BlueStore metadata import requires exactly one OSD logical volume; found {volume_count}")]
    UnsupportedCephBlueStoreLayout { volume_count: usize },
}

impl domain::error::ServiceErrorCategory for DataSourceError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::Io(_) | Self::Db(_) => domain::error::ErrorCategory::Io,
            Self::Evidence(_) => domain::error::ErrorCategory::Validation,
            Self::UnsupportedPlatform(_)
            | Self::UnsupportedFilesystem(_)
            | Self::UnsupportedCephBlueStore
            | Self::UnsupportedCephBlueStoreLayout { .. } => {
                domain::error::ErrorCategory::Unsupported
            }
        }
    }

    fn code(&self) -> Option<&'static str> {
        match self {
            Self::UnsupportedCephBlueStore => Some("CEPH_BLUESTORE_UNSUPPORTED"),
            Self::UnsupportedCephBlueStoreLayout { .. } => {
                Some("CEPH_BLUESTORE_LAYOUT_UNSUPPORTED")
            }
            _ => None,
        }
    }

    fn user_message(&self) -> Option<&'static str> {
        match self {
            Self::UnsupportedCephBlueStore => {
                Some("Ceph BlueStore OSD block device requires the metadata-only import workflow")
            }
            Self::UnsupportedCephBlueStoreLayout { .. } => {
                Some("This BlueStore device layout is not supported by the metadata-only import workflow")
            }
            _ => None,
        }
    }

    fn recoverable(&self) -> Option<bool> {
        match self {
            Self::UnsupportedCephBlueStore | Self::UnsupportedCephBlueStoreLayout { .. } => {
                Some(false)
            }
            _ => None,
        }
    }

    fn safe_details(&self) -> Option<serde_json::Value> {
        match self {
            Self::UnsupportedCephBlueStore => Some(serde_json::json!({
                "format": "cephBlueStore",
                "deviceRole": "osdBlock",
                "filesystem": false,
                "missingCapability": "radosPgObjectReconstruction"
            })),
            Self::UnsupportedCephBlueStoreLayout { volume_count } => Some(serde_json::json!({
                "format": "cephBlueStore",
                "filesystem": false,
                "volumeCount": volume_count,
                "supportedVolumeCount": 1,
                "missingCapability": "multiBlueStoreVolumeInventory"
            })),
            _ => None,
        }
    }

    fn suggestion(&self) -> Option<&'static str> {
        match self {
            Self::UnsupportedCephBlueStore => Some(
                "Import this source through the Ceph metadata workflow; BlueFS/RocksDB and RADOS object reconstruction remain unavailable.",
            ),
            Self::UnsupportedCephBlueStoreLayout { .. } => Some(
                "Import each BlueStore OSD device as a separate source; multi-volume inventory is not available yet.",
            ),
            _ => None,
        }
    }
}

pub type Result<T> = std::result::Result<T, DataSourceError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ImageFilesystemKind {
    Ntfs,
    Fat,
    Exfat,
    Iso9660,
    BitLocker,
    Ext4,
    F2fs,
    Erofs,
    Xfs,
    Btrfs,
    LvmPool,
}

impl ImageFilesystemKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ntfs => "NTFS",
            Self::Fat => "FAT",
            Self::Exfat => "EXFAT",
            Self::Iso9660 => "ISO9660",
            Self::BitLocker => "BitLocker",
            Self::Ext4 => "Ext4",
            Self::F2fs => "F2FS",
            Self::Erofs => "EROFS",
            Self::Xfs => "XFS",
            Self::Btrfs => "Btrfs",
            Self::LvmPool => "LVM",
        }
    }
}

impl std::fmt::Display for ImageFilesystemKind {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl std::str::FromStr for ImageFilesystemKind {
    type Err = DataSourceError;

    fn from_str(value: &str) -> Result<Self> {
        match value.to_ascii_uppercase().as_str() {
            "NTFS" => Ok(Self::Ntfs),
            "FAT" | "FAT12" | "FAT16" | "FAT32" => Ok(Self::Fat),
            "EXFAT" => Ok(Self::Exfat),
            "ISO9660" => Ok(Self::Iso9660),
            "BITLOCKER" => Ok(Self::BitLocker),
            "EXT4" => Ok(Self::Ext4),
            "F2FS" => Ok(Self::F2fs),
            "EROFS" => Ok(Self::Erofs),
            "XFS" => Ok(Self::Xfs),
            "BTRFS" => Ok(Self::Btrfs),
            "LVM" => Ok(Self::LvmPool),
            _ => Err(DataSourceError::UnsupportedFilesystem(value.into())),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ImageFilesystemSource {
    DirectVolume,
    MbrPartition,
    GptPartition,
    LvmLogicalVolume,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum UnsupportedImageKind {
    CephBlueStore,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct UnsupportedImageVolume {
    pub kind: UnsupportedImageKind,
    pub source: ImageFilesystemSource,
    pub name: Option<String>,
    pub size_bytes: Option<u64>,
    pub lvm_identity: Option<LvmLogicalVolumeIdentity>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LvmLogicalVolumeIdentity {
    pub vg_uuid: String,
    pub vg_name: String,
    pub lv_uuid: String,
    pub lv_name: String,
    pub pv_offsets: Vec<u64>,
    pub pv_sources: Vec<LvmPhysicalVolumeSource>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LvmPhysicalVolumeSource {
    pub source_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_kind: Option<DataSourceKind>,
    pub offset: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pv_uuid: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pv_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ImageFilesystemCandidate {
    pub partition_index: Option<usize>,
    pub partition_name: Option<String>,
    pub kind: ImageFilesystemKind,
    pub offset: u64,
    pub length: Option<u64>,
    pub source: ImageFilesystemSource,
    pub lvm_identity: Option<LvmLogicalVolumeIdentity>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PartitionStatus {
    Supported,
    Expanded,
    EncryptedBitLocker,
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PartitionRecord {
    pub index: usize,
    pub name: String,
    pub kind_label: String,
    pub type_guid: Option<String>,
    /// GPT unique partition GUID (Linux PARTUUID), never a filesystem UUID.
    pub gpt_partition_uuid: Option<String>,
    /// Filesystem UUID read from the filesystem superblock when available.
    pub filesystem_uuid: Option<String>,
    pub offset: u64,
    pub length: u64,
    pub status: PartitionStatus,
    pub filesystem: Option<ImageFilesystemKind>,
    pub lvm_identity: Option<LvmLogicalVolumeIdentity>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ImageFilesystemProbe {
    /// GPT disk GUID, distinct from partition and filesystem identities.
    pub gpt_disk_guid: Option<String>,
    pub candidates: Vec<ImageFilesystemCandidate>,
    pub partitions: Vec<PartitionRecord>,
    pub unsupported_volumes: Vec<UnsupportedImageVolume>,
    pub warnings: Vec<String>,
}

impl ImageFilesystemProbe {
    pub fn is_exclusively_bluestore_probe(&self) -> bool {
        self.candidates.is_empty()
            && self
                .unsupported_volumes
                .iter()
                .any(|volume| volume.kind == UnsupportedImageKind::CephBlueStore)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LvmDiscoverySource {
    pub source_path: PathBuf,
    pub source_kind: DataSourceKind,
}

impl LvmDiscoverySource {
    pub fn new(source_path: impl Into<PathBuf>, source_kind: DataSourceKind) -> Self {
        Self {
            source_path: source_path.into(),
            source_kind,
        }
    }
}
