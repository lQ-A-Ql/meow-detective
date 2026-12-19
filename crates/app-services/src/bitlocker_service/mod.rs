mod activation;
mod audit;
pub(crate) mod catalog;
mod context;
mod dictionary;
mod dictionary_backend;
mod dictionary_gpu;
mod dictionary_identity;
mod dictionary_parallel;
mod error;
mod key_store;
mod memory_recovery;
mod persistence;
mod restore_on_open;
mod source;
mod status;
mod use_cases;

pub use catalog::{
    prepare_unlocked_bitlocker_catalog, register_unlocked_bitlocker_catalog,
    unlocked_bitlocker_catalog_response, unlocked_bitlocker_catalog_seed, PreparedBitLockerCatalog,
};
pub use context::BitLockerRuntimeContext;
pub use dictionary::{
    try_password_dictionary, validate_dictionary_path, DictionaryAttackOutcome,
    DictionaryAttackProgress, DictionaryAttackRequest,
};
pub use dictionary_gpu::GpuError as BitLockerGpuError;
pub use error::BitLockerServiceError;
pub use key_store::{BitLockerKeyStore, BitLockerKeyStoreError, BitLockerKeyStoreOperation};
pub use memory_recovery::unlock_bitlocker_with_memory_image;
pub use persistence::{forget_persisted_bitlocker_key, restore_persisted_bitlocker_key};
pub use restore_on_open::{restore_enabled_bitlocker_volumes, BitLockerRestoreSummary};
pub use source::{open_source_read_only as resolve_bitlocker_volume, BitLockerSource};
pub use use_cases::{
    inspect_bitlocker_volume, lock_bitlocker_volume, unlock_bitlocker_with_password,
    unlock_bitlocker_with_recovery_password,
};

mod operation;
#[cfg(test)]
#[path = "../../tests/unit/bitlocker_service.rs"]
mod tests;
pub use operation::{
    execute_volume_read_operation, execute_volume_write_operation, VolumeOperation,
};

pub use evidence_access::bitlocker_runtime::BitLockerUnlockRegistry;
pub use volume_bitlocker::{BitLockerError, MetadataFingerprint, Passphrase, PersistedKeyBlob};
