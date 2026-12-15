//! Low-level storage primitives reserved exclusively for integration and adversarial tamper tests.
//!
//! Production source code outside `persistence-source` is prohibited from importing this module
//! by `scripts/check-stage6-persistence-boundary.ps1`.

pub use persistence_fjall::{
    clone_catalog_generation_with_control, clone_verified_generation_with_control, decode_key,
    encode_key, timeline_projection_marker_envelope, DatabaseConfig, KeyPart, KeyspaceName,
    ScanBounds, VersionedEnvelope, WriteAction, SOURCE_BUILD_DIRECTORY_PREFIX,
    SOURCE_GENERATION_MANIFEST_FILE, SOURCE_GENERATION_SEAL_FILE,
};
