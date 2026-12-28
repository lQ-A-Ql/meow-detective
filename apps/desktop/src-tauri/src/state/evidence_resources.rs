use std::sync::Arc;

use app_services::bitlocker_service::BitLockerUnlockRegistry;
use app_services::{bitlocker_service::BitLockerKeyStore, evidence::PreviewRuntimeRegistry};

use super::{AppState, BitLockerDictionaryAttackRegistry, HexSearchJobRegistry};

impl AppState {
    pub(crate) fn preview_runtime(&self) -> &Arc<PreviewRuntimeRegistry> {
        &self.preview_runtime
    }

    pub(crate) fn registry_browser(&self) -> &Arc<app_services::analysis::RegistryBrowserRegistry> {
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

    pub(crate) fn case_projection_requests(
        &self,
    ) -> &Arc<app_services::cases::CaseProjectionRequests> {
        &self.case_projection_requests
    }

    pub(crate) fn timeline_rebuilds(&self) -> &Arc<app_services::import::TimelineRebuildTracker> {
        &self.timeline_rebuilds
    }
}
