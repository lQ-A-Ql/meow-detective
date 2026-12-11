use super::{model, wire, CommandError};

message!(RegistryExtractionSummaryDto => RegistryExtractionSummary {
    result: receipt,
    status: status, total: direct, values: list, generated_at: time, warnings: direct,
});
message!(RegistryValueDto => RegistryValue {
    identity: optional,
    artifact_id: direct, file_id: direct, source_path: direct, hive_path: direct, key_path: direct,
    value_name: direct, value_type: direct, data: direct, parser: direct, created_at: time,
});
message!(RegistryHardwareDeviceDto => RegistryHardwareDevice {
    kind: direct, device_id: direct, name: direct, manufacturer: direct, properties: map,
    key_path: direct, value_name: direct, source_offset: direct,
});
message!(SamUserAccountDto => SamUserAccount {
    username: direct, rid: direct, rid_hex: direct, sid: direct, groups: direct, login_count: direct,
    last_login: optional_time, account_created: optional_time, account_status: direct, profile_path: direct,
    password_hash: direct, password_hash_type: direct, password_hint: direct, data_source_id: direct,
    hive_path: direct, key_path: direct, parser: direct,
});
message!(RegistryHiveOverviewDto => RegistryHiveOverview {
    hive_name: direct, status: status, key_value_count: direct, extracted_at: time,
    data_source_id: direct, source_path: direct, txlog_merged: direct, deleted_keys_found: direct,
});
message!(UserAssistEntryDto => UserAssistEntry {
    program_path: direct, exec_count: direct, last_exec_time: optional_time, is_suspicious: direct, suspicious_reason: direct,
});
message!(NetworkProfileDto => NetworkProfile {
    profile_guid: direct, profile_name: direct, description: direct, date_created: optional_time,
    date_last_connected: optional_time, name_type: direct, managed: direct, first_network: direct,
    default_gateway_mac_hex: direct, dns_suffix: direct, source_key_path: direct,
});
message!(RegistryNetworkAdapterDto => RegistryNetworkAdapter {
    guid: direct, name: direct, description: direct, mac_address: direct, permanent_mac_address: direct,
    ip_addresses: direct, subnet_masks: direct, gateways: direct, dhcp_enabled: direct, dhcp_server: direct,
    dns_servers: direct, pnp_instance_id: direct, service_name: direct,
});
message!(InstalledSoftwareDto => InstalledSoftware {
    display_name: direct, version: direct, publisher: direct, install_date: optional_time,
    estimated_size: direct, is_suspicious: direct,
});
message!(UsbDeviceHistoryDto => UsbDeviceHistory {
    device_name: direct, serial_number: direct, first_connect: optional_time, last_connect: optional_time,
    volume_label: direct, drive_letter: direct, file_system: direct, capacity: direct,
    is_suspicious: direct, suspicious_reason: direct,
});
message!(MountedDeviceDto => MountedDevice {
    device_name: direct, drive_letter: direct, volume_guid: direct, disk_signature_hex: direct, target_name: direct,
});
message!(SystemServiceDto => SystemService {
    service_name: direct, display_name: direct, image_path: direct, service_dll: direct,
    service_type: direct, start_type: direct, delayed_auto_start: direct, error_control: direct,
    group: direct, object_name: direct, depend_on_service: direct, depend_on_group: direct,
    failure_command: direct, required_privileges: direct, key_path: direct, key_last_write: optional_time,
});
message!(ShutdownTimeDto => ShutdownTime { key_path: direct, shutdown_time: time });
message!(ShimCacheEntryDto => ShimCacheEntry { path: direct, last_modified: optional_time, source_key_path: direct });
message!(WinlogonConfigDto => WinlogonConfig {
    shell: direct, userinit: direct, notify: direct, auto_admin_logon: direct,
    default_domain_name: direct, default_user_name: direct, key_path: direct,
});
message!(AppCompatLayerDto => AppCompatLayer {
    executable_path: direct, layer_string: direct, source_hive_path: direct, source_key_path: direct, last_write: optional_time,
});
message!(LsaPackageDto => LsaPackage {
    control_set: direct, authentication_packages: direct, notification_packages: direct, security_packages: direct,
});
message!(SecurityPolicyDto => SecurityPolicy {
    domain_name: direct, account_domain_name: direct, machine_sid: direct,
    audit_policy_hex: direct, source_key_path: direct, last_write: optional_time,
});
message!(LsaSecretDto => LsaSecret {
    secret_name: direct, version: direct, encrypted_blob_hex: direct, source_key_path: direct, last_write: optional_time,
});
message!(CachedCredentialDto => CachedCredential {
    entry_name: direct, encrypted_blob_hex: direct, source_key_path: direct, last_write: optional_time,
});
message!(OpenSaveMruEntryDto => OpenSaveMruEntry {
    extension: direct, value_name: direct, file_name: direct, raw_pidl_hex: direct, source_key_path: direct, last_write: optional_time,
});
message!(LastVisitedMruEntryDto => LastVisitedMruEntry {
    value_name: direct, path: direct, raw_pidl_hex: direct, source_key_path: direct, last_write: optional_time,
});
message!(RunMruEntryDto => RunMruEntry {
    value_name: direct, command: direct, source_key_path: direct, last_write: optional_time,
});
message!(ShellbagEntryDto => ShellbagEntry {
    path: direct, raw_pidl_hex: direct, node_slot: direct, source_key_path: direct, last_write: optional_time,
});
message!(MuiCacheEntryDto => MuiCacheEntry {
    program_path: direct, friendly_name: direct, source_key_path: direct, last_write: optional_time,
});
message!(AmcacheApplicationDto => AmcacheApplication {
    program_id: direct, name: direct, version: direct, publisher: direct, install_date: optional_time,
    source: direct, os_version_at_install_time: direct, registry_key_path: direct,
});
message!(AmcacheApplicationFileDto => AmcacheApplicationFile {
    program_id: direct, lower_case_long_path: direct, long_path_hash: direct, file_size: direct,
    product_name: direct, company_name: direct, file_version: direct, is_pe_file: direct, link_date: optional_time, registry_key_path: direct,
});
message!(RegistryRunKeyDto => RegistryRunKey {
    key_path: direct, value_name: direct, command: direct, timestamp: optional_time, scope: direct,
});
message!(RegistryStructuredSummaryDto => RegistryStructuredSummary {
    result: receipt,
    hive_overviews: list, hardware_devices: list, sam_users: list, user_assist_entries: list,
    network_adapters: list, network_profiles: list, installed_software: list, usb_devices: list,
    mounted_devices: list, system_services: list, shutdown_times: list, shimcache_entries: list,
    run_keys: list, open_save_mru: list, last_visited_mru: list, run_mru: list, shellbag_entries: list,
    muicache_entries: list, amcache_applications: list, amcache_application_files: list, winlogon_config: optional,
    lsa_packages: list, appcompat_layers: list, security_policies: list, lsa_secrets: list, cached_credentials: list,
    status: status, generated_at: time, warnings: direct,
});
