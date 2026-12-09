use std::sync::Arc;

use app_services::{bitlocker_service::BitLockerKeyStore, evidence::PreviewRuntimeRegistry};
use evidence_access::bitlocker_runtime::BitLockerUnlockRegistry;

use super::{AppState, BitLockerDictionaryAttackRegistry, HexSearchJobRegistry};

impl AppState {
    pub(crate) fn preview_runtime(&self) -> &Arc<PreviewRuntimeRegistry> {
        &self.preview_runtime
    }

    pub(crate) fn registry_browser(
        &self,
    ) -> &Arc<analysis_core::registry_browser_service::RegistryBrowserRegistry> {
        &self.registry_browser
    }

    pub(crate) fn bitlocker_runtime(&self) -> &Arc<BitLockerUnlockRegistry> {
        &self.bitlocker_runtime
    }

    pub(crate) fn bitlocker_key_store(&self) -> &Arc<dyn BitLockerKeyStore> {
        &self.bitlocker_key_store
    }

    pub(crate) fn bitlocker_dictionary_attacks(&self) -> &Arc<BitLockerDictionaryAttackRegistry> {
        &self.bitlocker_dictionary_attacks
    }

    pub(crate) fn hex_search_jobs(&self) -> &Arc<HexSearchJobRegistry> {
        &self.hex_search_jobs
    }
}
