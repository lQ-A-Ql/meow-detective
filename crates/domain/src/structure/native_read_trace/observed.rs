use serde::{Deserialize, Serialize};

use super::{digest, revision, text, NativeReadTraceError};
use crate::structure::{ByteRange, SourceRevisionRef};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum NativeReadObservation {
    Device {
        source: SourceRevisionRef,
        native_identity: String,
        range: ByteRange,
        bytes_read: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        error_kind: Option<String>,
    },
    RbdObject {
        native_identity: String,
        range: ByteRange,
        state: NativeObjectReadState,
        sources: Vec<SourceRevisionRef>,
        policy_sha256: String,
        object_versions: Vec<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeObjectReadState {
    Present,
    ProvenSparse,
    CacheReuse,
}

impl NativeReadObservation {
    pub fn sources(&self) -> &[SourceRevisionRef] {
        match self {
            Self::Device { source, .. } => std::slice::from_ref(source),
            Self::RbdObject { sources, .. } => sources,
        }
    }

    pub fn validate(&self) -> Result<(), NativeReadTraceError> {
        for source in self.sources() {
            revision(source)?;
        }
        match self {
            Self::Device {
                native_identity,
                range,
                bytes_read,
                error_kind,
                ..
            } => {
                text(native_identity)?;
                if *bytes_read > range.length() {
                    return Err(NativeReadTraceError::Invalid("observed device length"));
                }
                if let Some(kind) = error_kind {
                    text(kind)?;
                }
            }
            Self::RbdObject {
                native_identity,
                sources,
                policy_sha256,
                object_versions,
                state,
                ..
            } => {
                text(native_identity)?;
                digest(policy_sha256)?;
                for version in object_versions {
                    digest(version)?;
                }
                if sources.is_empty()
                    || (*state == NativeObjectReadState::ProvenSparse) != object_versions.is_empty()
                {
                    return Err(NativeReadTraceError::Invalid("object coverage"));
                }
            }
        }
        Ok(())
    }
}
