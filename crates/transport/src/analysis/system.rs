use super::{model, wire, CommandError};

message!(AnalysisSystemInfoDto => SystemInfo {
    result: receipt,
    computer_name: direct, os_version: direct, build_number: direct, install_date: optional_time,
    registered_owner: direct, organization: direct, product_id: direct, network_adapters: list,
    boot_history: list, timezone: direct, shutdown_time: optional_time, language: direct,
    status: status, warnings: direct, provenance: list, field_provenance: list,
});
message!(AnalysisNetworkAdapterDto => NetworkAdapter {
    name: direct, mac_address: direct, ip_addresses: direct, dhcp_enabled: direct, dhcp_server: direct,
});
message!(AnalysisBootRecordDto => BootRecord {
    timestamp: time, boot_type: direct, source: direct, event_id: direct, record_id: direct,
    note: direct, details: map, provenance: required,
});
message!(AnalysisProvenanceDto => Provenance {
    data_source_id: direct, artifact_path: direct, parser: direct, parsed_at: time,
    status: status, warnings: direct,
});
message!(AnalysisFieldProvenanceDto => FieldProvenance {
    field: direct, value_name: direct, key_path: direct, hive_path: direct, parser: direct,
});
message!(AndroidDeviceInfoDto => AndroidDeviceInfo {
    result: receipt,
    status: status, model: direct, manufacturer: direct, android_version: direct, sdk_int: direct,
    build_id: direct, build_fingerprint: direct, serial_number: direct, android_id: direct,
    imei: direct, facts: list, warnings: direct,
});
message!(AndroidDeviceFactDto => AndroidDeviceFact {
    field: direct, value: direct, confidence: direct, source_file_id: direct, source_path: direct,
    parser: direct, warning: direct,
});
message!(AndroidPackageSummaryDto => AndroidPackageSummary {
    result: receipt,
    status: status, total_count: direct, page_total: direct, packages: list, warnings: direct,
});
message!(AndroidPackageDto => AndroidPackage {
    package_name: direct, app_name: direct, version_code: direct, install_time: optional_time,
    update_time: optional_time, installer: direct, uid: direct, user_id: direct, user_state: direct,
    code_path: direct, source_file_id: direct, source_path: direct, parser: direct, icon_data_url: direct, warning: direct,
});
message!(EvidenceSourceDto => EvidenceSource {
    file_id: direct, path: direct, size: direct, evidence_kind: direct, parser: direct,
    status: status, artifact_count: direct, warnings: direct,
});
message!(EvidenceCategoryDto => EvidenceCategory {
    category: direct, display_name: direct, status: status, file_count: direct, total_size: direct,
    artifact_count: direct, confidence: direct, sources: list, warnings: direct, provenance: list,
});
message!(EvidenceClassificationTotalsDto => EvidenceClassificationTotals {
    category_count: direct, candidate_file_count: direct, total_size: direct, artifact_count: direct,
});
message!(EvidenceClassificationSummaryDto => EvidenceClassificationSummary {
    result: receipt,
    status: status, categories: list, totals: required, generated_at: time, warnings: direct,
});
