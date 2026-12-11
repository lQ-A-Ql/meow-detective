use crate::analysis_service::error::AnalysisServiceError;
use crate::analysis_service::extraction::artifact_query::{
    query_artifact_rows, status_from_total, AnalysisArtifactRow,
};
use crate::analysis_service::extraction::attr_mapping::{
    bool_attr, i32_attr, optional_i64_attr, optional_string_attr, string_attr, string_vec_attr,
    u64_attr,
};
use crate::analysis_service::AnalysisQuerySource;
use chrono::Utc;
use domain::analysis_query::{
    BrowserCookieDto, BrowserDownloadDto, BrowserExtensionDto, BrowserHistorySummaryDto,
    BrowserPasswordDto, BrowserSessionTabDto, BrowserVisitDto,
};

pub fn get_browser_history_summary(
    conn: &dyn AnalysisQuerySource,
    offset: u64,
    limit: u32,
) -> Result<BrowserHistorySummaryDto, AnalysisServiceError> {
    let totals = BrowserTotals::load(conn)?;
    let visits = map_visits(query_artifact_rows(
        conn,
        &["BrowserHistory"],
        offset,
        limit,
    )?);
    let downloads = map_downloads(query_artifact_rows(
        conn,
        &["BrowserDownload"],
        offset,
        limit,
    )?);
    let cookies = map_cookies(query_artifact_rows(
        conn,
        &["BrowserCookie"],
        offset,
        limit,
    )?);
    let sessions = map_sessions(query_artifact_rows(
        conn,
        &["BrowserSessionTab"],
        offset,
        limit,
    )?);
    let passwords = map_passwords(query_artifact_rows(
        conn,
        &["BrowserPassword"],
        offset,
        limit,
    )?);
    let extensions = map_extensions(query_artifact_rows(
        conn,
        &["BrowserExtension"],
        offset,
        limit,
    )?);
    Ok(BrowserHistorySummaryDto {
        result: conn.result(),
        status: status_from_total(totals.total()),
        visit_total: totals.visits,
        download_total: totals.downloads,
        cookie_total: totals.cookies,
        session_total: totals.sessions,
        password_total: totals.passwords,
        extension_total: totals.extensions,
        visits,
        downloads,
        cookies,
        sessions,
        passwords,
        extensions,
        generated_at: Utc::now().to_rfc3339(),
        warnings: Vec::new(),
    })
}

struct BrowserTotals {
    visits: u64,
    downloads: u64,
    cookies: u64,
    sessions: u64,
    passwords: u64,
    extensions: u64,
}

impl BrowserTotals {
    fn load(conn: &dyn AnalysisQuerySource) -> Result<Self, AnalysisServiceError> {
        let totals = conn
            .artifacts()
            .count_by_family()?
            .into_iter()
            .collect::<std::collections::HashMap<_, _>>();
        let count = |family| totals.get(family).copied().unwrap_or(0);
        Ok(Self {
            visits: count("BrowserHistory"),
            downloads: count("BrowserDownload"),
            cookies: count("BrowserCookie"),
            sessions: count("BrowserSessionTab"),
            passwords: count("BrowserPassword"),
            extensions: count("BrowserExtension"),
        })
    }

    fn total(&self) -> u64 {
        self.visits
            + self.downloads
            + self.cookies
            + self.sessions
            + self.passwords
            + self.extensions
    }
}

fn map_visits(rows: Vec<AnalysisArtifactRow>) -> Vec<BrowserVisitDto> {
    rows.into_iter()
        .map(|row| BrowserVisitDto {
            identity: row.identity,
            artifact_id: row.id,
            file_id: row.source_object_id.unwrap_or_default(),
            source_path: string_attr(&row.attrs, "sourcePath"),
            browser: string_attr(&row.attrs, "browser"),
            profile: string_attr(&row.attrs, "profile"),
            url: string_attr(&row.attrs, "url"),
            title: string_attr(&row.attrs, "title"),
            visit_time: optional_string_attr(&row.attrs, "visitTime"),
            visit_count: u64_attr(&row.attrs, "visitCount"),
            record_kind: optional_string_attr(&row.attrs, "historyRecordKind"),
            row_id: optional_string_attr(&row.attrs, "rowId"),
            visit_id: optional_string_attr(&row.attrs, "visitId"),
            raw_timestamp: optional_string_attr(&row.attrs, "rawTimestamp"),
            raw_time_basis: optional_string_attr(&row.attrs, "rawTimeBasis"),
        })
        .collect()
}

fn map_downloads(rows: Vec<AnalysisArtifactRow>) -> Vec<BrowserDownloadDto> {
    rows.into_iter()
        .map(|row| BrowserDownloadDto {
            identity: row.identity,
            artifact_id: row.id,
            file_id: row.source_object_id.unwrap_or_default(),
            source_path: string_attr(&row.attrs, "sourcePath"),
            browser: string_attr(&row.attrs, "browser"),
            profile: string_attr(&row.attrs, "profile"),
            source_profile: string_attr(&row.attrs, "sourceProfile"),
            url: string_attr(&row.attrs, "url"),
            target_path: string_attr(&row.attrs, "targetPath"),
            start_time: optional_string_attr(&row.attrs, "startTime"),
            total_bytes: u64_attr(&row.attrs, "totalBytes"),
        })
        .collect()
}

fn map_cookies(rows: Vec<AnalysisArtifactRow>) -> Vec<BrowserCookieDto> {
    rows.into_iter()
        .map(|row| BrowserCookieDto {
            identity: row.identity,
            artifact_id: row.id,
            file_id: row.source_object_id.unwrap_or_default(),
            source_path: string_attr(&row.attrs, "sourcePath"),
            browser: string_attr(&row.attrs, "browser"),
            profile: optional_string_attr(&row.attrs, "profile"),
            domain: string_attr(&row.attrs, "domain"),
            name: string_attr(&row.attrs, "name"),
            value_preview: optional_string_attr(&row.attrs, "valuePreview"),
            expiry: optional_string_attr(&row.attrs, "expiry"),
            secure: bool_attr(&row.attrs, "secure"),
            http_only: bool_attr(&row.attrs, "httpOnly"),
            same_site: optional_i64_attr(&row.attrs, "sameSite"),
            decryption_status: optional_string_attr(&row.attrs, "decryptionStatus"),
            decryption_detail: optional_string_attr(&row.attrs, "decryptionDetail"),
        })
        .collect()
}

fn map_sessions(rows: Vec<AnalysisArtifactRow>) -> Vec<BrowserSessionTabDto> {
    rows.into_iter()
        .map(|row| BrowserSessionTabDto {
            identity: row.identity,
            artifact_id: row.id,
            file_id: row.source_object_id.unwrap_or_default(),
            source_path: string_attr(&row.attrs, "sourcePath"),
            browser: string_attr(&row.attrs, "browser"),
            profile: optional_string_attr(&row.attrs, "profile"),
            url: string_attr(&row.attrs, "url"),
            title: optional_string_attr(&row.attrs, "title"),
            window_index: i32_attr(&row.attrs, "windowIndex"),
            tab_index: i32_attr(&row.attrs, "tabIndex"),
            last_active: optional_string_attr(&row.attrs, "lastActive"),
        })
        .collect()
}

fn map_passwords(rows: Vec<AnalysisArtifactRow>) -> Vec<BrowserPasswordDto> {
    rows.into_iter()
        .map(|row| BrowserPasswordDto {
            identity: row.identity,
            artifact_id: row.id,
            file_id: row.source_object_id.unwrap_or_default(),
            source_path: string_attr(&row.attrs, "sourcePath"),
            browser: string_attr(&row.attrs, "browser"),
            profile: optional_string_attr(&row.attrs, "profile"),
            url: string_attr(&row.attrs, "url"),
            username: string_attr(&row.attrs, "username"),
            password_preview: optional_string_attr(&row.attrs, "passwordPreview"),
            created_at: optional_string_attr(&row.attrs, "createdAt"),
            times_used: u64_attr(&row.attrs, "timesUsed"),
            decryption_status: optional_string_attr(&row.attrs, "decryptionStatus"),
            decryption_detail: optional_string_attr(&row.attrs, "decryptionDetail"),
        })
        .collect()
}

fn map_extensions(rows: Vec<AnalysisArtifactRow>) -> Vec<BrowserExtensionDto> {
    rows.into_iter()
        .map(|row| BrowserExtensionDto {
            identity: row.identity,
            artifact_id: row.id,
            file_id: row.source_object_id.unwrap_or_default(),
            source_path: string_attr(&row.attrs, "sourcePath"),
            browser: string_attr(&row.attrs, "browser"),
            profile: string_attr(&row.attrs, "profile"),
            source_profile: string_attr(&row.attrs, "sourceProfile"),
            id: string_attr(&row.attrs, "id"),
            name: string_attr(&row.attrs, "name"),
            version: string_attr(&row.attrs, "version"),
            active: bool_attr(&row.attrs, "active"),
            user_disabled: bool_attr(&row.attrs, "userDisabled"),
            install_date: optional_string_attr(&row.attrs, "installDate"),
            update_date: optional_string_attr(&row.attrs, "updateDate"),
            signed_state: optional_string_attr(&row.attrs, "signedState"),
            permissions: string_vec_attr(&row.attrs, "permissions"),
        })
        .collect()
}
