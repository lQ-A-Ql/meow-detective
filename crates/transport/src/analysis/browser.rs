use super::{model, wire, CommandError};

message!(BrowserHistorySummaryDto => BrowserHistorySummary {
    result: receipt,
    status: status, visit_total: direct, download_total: direct, cookie_total: direct, session_total: direct,
    password_total: direct, extension_total: direct, visits: list, downloads: list, cookies: list,
    sessions: list, passwords: list, extensions: list, generated_at: time, warnings: direct,
});
message!(BrowserVisitDto => BrowserVisit {
    identity: optional,
    artifact_id: direct, file_id: direct, source_path: direct, browser: direct, profile: direct,
    url: direct, title: direct, visit_time: optional_time, visit_count: direct, record_kind: direct,
    row_id: direct, visit_id: direct, raw_timestamp: direct, raw_time_basis: direct,
});
message!(BrowserDownloadDto => BrowserDownload {
    identity: optional,
    artifact_id: direct, file_id: direct, source_path: direct, browser: direct, profile: direct,
    source_profile: direct, url: direct, target_path: direct, start_time: optional_time, total_bytes: direct,
});
message!(BrowserCookieDto => BrowserCookie {
    identity: optional,
    artifact_id: direct, file_id: direct, source_path: direct, browser: direct, profile: direct,
    domain: direct, name: direct, value_preview: direct, expiry: optional_time, secure: direct,
    http_only: direct, same_site: direct, decryption_status: direct, decryption_detail: direct,
});
message!(BrowserSessionTabDto => BrowserSessionTab {
    identity: optional,
    artifact_id: direct, file_id: direct, source_path: direct, browser: direct, profile: direct,
    url: direct, title: direct, window_index: direct, tab_index: direct, last_active: optional_time,
});
message!(BrowserPasswordDto => BrowserPassword {
    identity: optional,
    artifact_id: direct, file_id: direct, source_path: direct, browser: direct, profile: direct,
    url: direct, username: direct, password_preview: direct, created_at: optional_time, times_used: direct,
    decryption_status: direct, decryption_detail: direct,
});
message!(BrowserExtensionDto => BrowserExtension {
    identity: optional,
    artifact_id: direct, file_id: direct, source_path: direct, browser: direct, profile: direct,
    source_profile: direct, id: direct, name: direct, version: direct, active: direct, user_disabled: direct,
    install_date: optional_time, update_date: optional_time, signed_state: direct, permissions: direct,
});
