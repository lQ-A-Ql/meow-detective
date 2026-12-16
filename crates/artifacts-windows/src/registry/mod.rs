pub(crate) mod browser;
pub(crate) mod error;
pub(crate) mod hash_decrypt;
pub(crate) mod hash_encrypt;
mod input;
pub(crate) mod log_replay;
pub(crate) mod lookup;
pub(crate) mod reader;
pub(crate) mod recovery;
pub(crate) mod sam_edit;
pub(crate) mod sam_structs;
pub(crate) mod snapshot;
pub(crate) mod util;

#[cfg(test)]
#[path = "../../tests/unit/registry/mod.rs"]
mod tests;

pub use error::RegistryError;
pub use input::RegistryHiveSource;
pub use recovery::{scan_deleted_registry_cells, RecoverResult, RecoveredKey, RecoveredValue};
pub use snapshot::RegistrySnapshot;

pub use browser::{
    BrowserError, BrowserKey, BrowserOverlaySource, BrowserPage, BrowserSearchHit,
    BrowserSearchPage, BrowserValue, HiveSnapshot, ProvenanceSpan, ValueRange,
};
pub use log_replay::{
    prepare_log_replay, HiveLog, LogDisposition, LogFormat, LogReplayError, LogReplayFailure,
    LogReplayPlan, LogReplayReport, LogReport, LogSlot, RecoveryState, ReplayedHive,
};
pub use lookup::hardware::{RegistryHardwareInfo, RegistryHardwareRecord};
pub use lookup::lsa::{
    decrypt_lsa_secrets, DpapiSystemKeys, LsaDecryptedSecret, LsaDecryptedSecrets, TbalSecret,
};
pub use lookup::types::{
    AmcacheApplicationEntry, AmcacheApplicationFileEntry, AppCompatLayerEntry,
    CachedCredentialEntry, InstalledSoftwareInfo, LastVisitedMruEntry, LsaPackages, LsaSecretEntry,
    MountPoint, MountedDeviceEntry, MuiCacheEntry, NetworkAdapterInfo, NetworkProfileEntry,
    NtuserInfo, OpenSaveMruEntry, ParsedRegistryField, PortableDeviceEntry, RecentDoc,
    RegistryRunKey, RunMruEntry, SamGroup, SamInfo, SamUser, SecurityPolicyEntry, ServiceStartType,
    ServiceType, ShellbagEntry, ShimCacheEntry, ShutdownTimeEntry, SoftwareHiveInfo,
    SystemHiveInfo, SystemServiceEntry, SystemServiceInfo, TxlogTimestampInfo,
    UsbDeviceHistoryEntry, UsbVolumeEntry, UserAssistEntry, WinlogonConfig,
};
pub use lookup::{
    extract_amcache_entries, extract_appcompat_layers_from_ntuser_hive,
    extract_appcompat_layers_from_software_hive, extract_cached_credentials_from_security_hive,
    extract_installed_software, extract_lsa_packages_from_system_hive,
    extract_lsa_secrets_from_security_hive, extract_machine_run_keys_from_software_hive,
    extract_mounted_devices_from_system_hive, extract_muicache_from_usrclass_hive,
    extract_network_adapters_from_system_hive, extract_network_profiles_from_software_hive,
    extract_ntuser_fields, extract_ntuser_fields_with_txlog,
    extract_portable_devices_from_software_hive, extract_sam_fields, extract_sam_fields_with_txlog,
    extract_security_policy_from_security_hive,
    extract_security_policy_from_security_hive_with_txlog, extract_services_from_system_hive,
    extract_shellbags_from_usrclass_hive, extract_shimcache_from_system_hive,
    extract_shutdown_time_from_system_hive, extract_software_hive_fields,
    extract_software_hive_fields_with_txlog, extract_system_hive_fields,
    extract_system_hive_fields_with_txlog, extract_usb_devices_from_system_hive,
    extract_winlogon_fields_from_software_hive, AmcacheInfo,
};
pub use reader::HiveView;
pub use sam_edit::{
    account_password_is_blank, apply_bypass, derive_hbootkey_from_hives, list_accounts,
    SamAccountInfo, SamBypassAction, SamEditOutcome,
};
pub use sam_structs::{extract_boot_key, SamPasswordPolicy};
