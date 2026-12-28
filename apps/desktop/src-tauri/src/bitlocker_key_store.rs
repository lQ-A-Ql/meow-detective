use std::sync::Arc;

use app_services::bitlocker_service::BitLockerKeyStore;

#[cfg(windows)]
mod platform {
    use app_services::bitlocker_service::{
        BitLockerError, BitLockerKeyStore, BitLockerKeyStoreError, BitLockerKeyStoreOperation,
        MetadataFingerprint, PersistedKeyBlob,
    };
    use infrastructure::windows_platform::{
        delete_generic_credential, read_generic_credential, write_generic_credential,
        CredentialPlatformError,
    };

    pub struct WindowsCredentialBitLockerKeyStore;

    impl BitLockerKeyStore for WindowsCredentialBitLockerKeyStore {
        fn load(
            &self,
            fingerprint: &MetadataFingerprint,
        ) -> Result<Option<PersistedKeyBlob>, BitLockerKeyStoreError> {
            match read_generic_credential(&fingerprint.credential_target()) {
                Ok(Some(bytes)) => PersistedKeyBlob::from_storage(bytes.to_vec())
                    .map(Some)
                    .map_err(BitLockerKeyStoreError::CorruptBlob),
                Ok(None) => Ok(None),
                Err(error) => Err(map_error(BitLockerKeyStoreOperation::Load, error)),
            }
        }

        fn store(
            &self,
            fingerprint: &MetadataFingerprint,
            blob: PersistedKeyBlob,
        ) -> Result<(), BitLockerKeyStoreError> {
            let bytes = blob.expose_for_storage();
            write_generic_credential(
                &fingerprint.credential_target(),
                "Meow_Detective",
                "Meow_Detective verified BitLocker volume key",
                bytes,
            )
            .map_err(|error| map_error(BitLockerKeyStoreOperation::Store, error))
        }

        fn delete(
            &self,
            fingerprint: &MetadataFingerprint,
        ) -> Result<bool, BitLockerKeyStoreError> {
            delete_generic_credential(&fingerprint.credential_target())
                .map_err(|error| map_error(BitLockerKeyStoreOperation::Delete, error))
        }
    }

    fn map_error(
        operation: BitLockerKeyStoreOperation,
        error: CredentialPlatformError,
    ) -> BitLockerKeyStoreError {
        match error {
            CredentialPlatformError::BlobTooLarge => {
                BitLockerKeyStoreError::CorruptBlob(BitLockerError::PersistedKeyInvalid {
                    reason: "credential blob length exceeds the platform field",
                })
            }
            CredentialPlatformError::NullBlob => {
                BitLockerKeyStoreError::CorruptBlob(BitLockerError::PersistedKeyInvalid {
                    reason: "credential blob pointer is null",
                })
            }
            CredentialPlatformError::OsError(system_code) => BitLockerKeyStoreError::Platform {
                operation,
                system_code,
            },
        }
    }
}

#[cfg(windows)]
pub fn platform_bitlocker_key_store() -> Arc<dyn BitLockerKeyStore> {
    Arc::new(platform::WindowsCredentialBitLockerKeyStore)
}

#[cfg(not(windows))]
pub fn platform_bitlocker_key_store() -> Arc<dyn BitLockerKeyStore> {
    Arc::new(UnsupportedBitLockerKeyStore)
}

#[cfg(not(windows))]
struct UnsupportedBitLockerKeyStore;

#[cfg(not(windows))]
impl BitLockerKeyStore for UnsupportedBitLockerKeyStore {
    fn load(
        &self,
        _fingerprint: &app_services::bitlocker_service::MetadataFingerprint,
    ) -> Result<
        Option<app_services::bitlocker_service::PersistedKeyBlob>,
        app_services::bitlocker_service::BitLockerKeyStoreError,
    > {
        Err(app_services::bitlocker_service::BitLockerKeyStoreError::Unsupported)
    }

    fn store(
        &self,
        _fingerprint: &app_services::bitlocker_service::MetadataFingerprint,
        _blob: app_services::bitlocker_service::PersistedKeyBlob,
    ) -> Result<(), app_services::bitlocker_service::BitLockerKeyStoreError> {
        Err(app_services::bitlocker_service::BitLockerKeyStoreError::Unsupported)
    }

    fn delete(
        &self,
        _fingerprint: &app_services::bitlocker_service::MetadataFingerprint,
    ) -> Result<bool, app_services::bitlocker_service::BitLockerKeyStoreError> {
        Err(app_services::bitlocker_service::BitLockerKeyStoreError::Unsupported)
    }
}

#[cfg(test)]
#[path = "../tests/unit/bitlocker_key_store.rs"]
mod tests;
