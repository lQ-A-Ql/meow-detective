use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{
    canonical_blake3, ByteRange, CanonicalIdentityError, SourceCaptureRef, VersionSelectionError,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StorageProposal {
    pub captures: Vec<SourceCaptureRef>,
    pub windows: BTreeMap<String, Vec<ByteRange>>,
    pub mapping: String,
}

impl StorageProposal {
    pub fn id(&self) -> Result<String, CanonicalIdentityError> {
        canonical_blake3("storage-proposal-v1", self)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StoragePublication {
    Automatic,
    Inspect,
    Selected(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StorageSelection {
    pub windows: BTreeMap<String, Vec<ByteRange>>,
    pub publication: StoragePublication,
}

impl StorageSelection {
    pub fn validate(&self) -> Result<(), VersionSelectionError> {
        if let StoragePublication::Selected(id) = &self.publication {
            if !crate::digest::is_digest_256(id) {
                return Err(VersionSelectionError::InvalidWitness);
            }
        }
        if self.windows.values().map(Vec::len).sum::<usize>() > 4096 {
            return Err(VersionSelectionError::InvalidWindows);
        }
        for (source, ranges) in &self.windows {
            if source.trim().is_empty()
                || ranges.is_empty()
                || ranges.iter().any(|range| range.is_empty())
                || ranges
                    .windows(2)
                    .any(|pair| pair[0].end() > pair[1].start())
            {
                return Err(VersionSelectionError::InvalidWindows);
            }
        }
        Ok(())
    }
}
