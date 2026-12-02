use serde::{Deserialize, Deserializer};

use crate::structure::{MdMetadataVersion, NativeVersion};

use super::{validation, EvidenceLineageError};

pub(super) fn validate(version: &NativeVersion) -> Result<(), EvidenceLineageError> {
    match version {
        NativeVersion::Btrfs {
            fsid,
            device_count,
            mapping_sha256,
            ..
        } => {
            validation::text(fsid, "fsid")?;
            validation::digest(mapping_sha256, "mapping_sha256")?;
            if *device_count == 0 {
                return Err(EvidenceLineageError::InvalidNativeVersion);
            }
        }
        NativeVersion::LvmCommitted { vg_uuid, .. } => {
            validation::text(vg_uuid, "vg_uuid")?;
        }
        NativeVersion::CephRbd {
            image_id,
            pool_id,
            lineage_sha256,
            ..
        } => {
            validation::text(image_id, "image_id")?;
            validation::digest(lineage_sha256, "lineage_sha256")?;
            if *pool_id < 0 {
                return Err(EvidenceLineageError::InvalidNativeVersion);
            }
        }
        NativeVersion::CephFs {
            filesystem_id,
            namespace_input_sha256,
            journal_boundary_sha256,
            ..
        } => {
            validation::digest(namespace_input_sha256, "namespace_input_sha256")?;
            if let Some(digest) = journal_boundary_sha256 {
                validation::digest(digest, "journal_boundary_sha256")?;
            }
            if *filesystem_id < 0 {
                return Err(EvidenceLineageError::InvalidNativeVersion);
            }
        }
        NativeVersion::LvmLabel | NativeVersion::Md { .. } => {}
    }
    Ok(())
}

pub(super) fn deserialize_versions<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<NativeVersion>, D::Error> {
    let versions = Vec::<StrictVersion>::deserialize(deserializer)?;
    Ok(versions.into_iter().map(|value| value.0).collect())
}

struct StrictVersion(NativeVersion);

impl<'de> Deserialize<'de> for StrictVersion {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = NativeVersion::from(VersionRecord::deserialize(deserializer)?);
        validate(&value).map_err(serde::de::Error::custom)?;
        Ok(Self(value))
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum VersionRecord {
    Btrfs {
        fsid: String,
        generation: u64,
        device_count: u64,
        mapping_sha256: String,
    },
    LvmLabel {},
    LvmCommitted {
        vg_uuid: String,
        seqno: u64,
    },
    Md {
        metadata_version: MdMetadataVersion,
        events: u64,
    },
    CephRbd {
        image_id: String,
        pool_id: i64,
        snapshot_id: Option<u64>,
        lineage_sha256: String,
    },
    CephFs {
        filesystem_id: i64,
        fsmap_epoch: u32,
        mdsmap_epoch: u32,
        namespace_input_sha256: String,
        journal_boundary_sha256: Option<String>,
    },
}

impl From<VersionRecord> for NativeVersion {
    fn from(value: VersionRecord) -> Self {
        match value {
            VersionRecord::Btrfs {
                fsid,
                generation,
                device_count,
                mapping_sha256,
            } => Self::Btrfs {
                fsid,
                generation,
                device_count,
                mapping_sha256,
            },
            VersionRecord::LvmLabel {} => Self::LvmLabel,
            VersionRecord::LvmCommitted { vg_uuid, seqno } => Self::LvmCommitted { vg_uuid, seqno },
            VersionRecord::Md {
                metadata_version,
                events,
            } => Self::Md {
                metadata_version,
                events,
            },
            VersionRecord::CephRbd {
                image_id,
                pool_id,
                snapshot_id,
                lineage_sha256,
            } => Self::CephRbd {
                image_id,
                pool_id,
                snapshot_id,
                lineage_sha256,
            },
            VersionRecord::CephFs {
                filesystem_id,
                fsmap_epoch,
                mdsmap_epoch,
                namespace_input_sha256,
                journal_boundary_sha256,
            } => Self::CephFs {
                filesystem_id,
                fsmap_epoch,
                mdsmap_epoch,
                namespace_input_sha256,
                journal_boundary_sha256,
            },
        }
    }
}
