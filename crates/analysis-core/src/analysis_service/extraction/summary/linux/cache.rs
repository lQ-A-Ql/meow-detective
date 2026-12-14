use crate::analysis_service::error::AnalysisServiceError;
use crate::analysis_service::AnalysisQuerySource;
use domain::analysis_query::LinuxArtifactSummaryDto;
use persistence_source::fjall::{encode_key, KeyPart, KeyspaceName, PersistMode};
use persistence_sqlite::repositories::analysis_scan_repo::AnalysisScanRepo;
use rusqlite::Connection;
use serde::{de::DeserializeOwned, Serialize};

const CACHE_FAMILY: &str = "linux.summary";
const CACHE_SCHEMA_VERSION: u32 = 2;

#[derive(Debug, Clone, Copy)]
pub(super) struct LinuxSummaryRevisions {
    artifact: u64,
    analysis: u64,
}

impl LinuxSummaryRevisions {
    pub(super) fn load(conn: &dyn AnalysisQuerySource) -> Result<Self, AnalysisServiceError> {
        Ok(Self {
            artifact: conn.artifacts().cursor_revision()?,
            analysis: AnalysisScanRepo::new(conn.connection()).revision()?,
        })
    }

    pub(super) const fn artifact(self) -> u64 {
        self.artifact
    }

    pub(super) const fn analysis(self) -> u64 {
        self.analysis
    }
}

pub(super) fn read_static<T: DeserializeOwned>(
    conn: &dyn AnalysisQuerySource,
    revisions: LinuxSummaryRevisions,
) -> Result<Option<T>, AnalysisServiceError> {
    read(conn, static_key(conn, revisions)?)
}

pub(super) fn write_static<T: Serialize>(
    conn: &Connection,
    revisions: LinuxSummaryRevisions,
    value: &T,
) -> Result<(), AnalysisServiceError> {
    write(conn, static_key(conn, revisions)?, value)
}

pub(super) fn read_page<T: DeserializeOwned>(
    conn: &dyn AnalysisQuerySource,
    revisions: LinuxSummaryRevisions,
    offset: u64,
    limit: u32,
) -> Result<Option<T>, AnalysisServiceError> {
    read(conn, page_key(conn, revisions, offset, limit)?)
}

pub(super) fn write_page<T: Serialize>(
    conn: &Connection,
    revisions: LinuxSummaryRevisions,
    offset: u64,
    limit: u32,
    value: &T,
) -> Result<(), AnalysisServiceError> {
    write(conn, page_key(conn, revisions, offset, limit)?, value)
}

fn static_key(
    conn: &dyn AnalysisQuerySource,
    revisions: LinuxSummaryRevisions,
) -> Result<Vec<u8>, AnalysisServiceError> {
    let source_id = source_id(conn)?;
    encode_key(
        CACHE_FAMILY,
        &[
            KeyPart::U32(CACHE_SCHEMA_VERSION),
            KeyPart::Text(source_id),
            KeyPart::Text("static".into()),
            KeyPart::U64(revisions.artifact),
            KeyPart::U64(revisions.analysis),
        ],
    )
    .map_err(|error| AnalysisServiceError::Other(error.to_string()))
}

fn page_key(
    conn: &dyn AnalysisQuerySource,
    revisions: LinuxSummaryRevisions,
    offset: u64,
    limit: u32,
) -> Result<Vec<u8>, AnalysisServiceError> {
    let source_id = source_id(conn)?;
    encode_key(
        CACHE_FAMILY,
        &[
            KeyPart::U32(CACHE_SCHEMA_VERSION),
            KeyPart::Text(source_id),
            KeyPart::Text("page".into()),
            KeyPart::U64(revisions.artifact),
            KeyPart::U64(revisions.analysis),
            KeyPart::U64(offset),
            KeyPart::U32(limit),
        ],
    )
    .map_err(|error| AnalysisServiceError::Other(error.to_string()))
}

fn source_id(conn: &dyn AnalysisQuerySource) -> Result<String, AnalysisServiceError> {
    persistence_source::control::identity::source_id(conn.connection())?
        .ok_or_else(|| AnalysisServiceError::InvalidInput("source identity is missing".into()))
}

fn read<T: DeserializeOwned>(
    conn: &dyn AnalysisQuerySource,
    key: Vec<u8>,
) -> Result<Option<T>, AnalysisServiceError> {
    let Some(value) = conn.read_summary_cache(&key)? else {
        return Ok(None);
    };
    serde_json::from_slice(&value).map(Some).map_err(|error| {
        AnalysisServiceError::Other(format!("decode Linux summary cache: {error}"))
    })
}

fn write<T: Serialize>(
    conn: &Connection,
    key: Vec<u8>,
    value: &T,
) -> Result<(), AnalysisServiceError> {
    let Some(store) = persistence_source::runtime::open_store(conn)? else {
        return Err(AnalysisServiceError::InvalidInput(
            "source detail storage is missing".into(),
        ));
    };
    let value = serde_json::to_vec(value).map_err(|error| {
        AnalysisServiceError::Other(format!("encode Linux summary cache: {error}"))
    })?;
    store
        .write_raw(KeyspaceName::Meta, key, value, PersistMode::SyncData)
        .map_err(|error| AnalysisServiceError::Other(error.to_string()))?;
    Ok(())
}

pub(super) fn bind_cached_identities(
    source: &dyn AnalysisQuerySource,
    summary: &mut LinuxArtifactSummaryDto,
) -> Result<(), AnalysisServiceError> {
    macro_rules! bind {
        ($($field:ident),+ $(,)?) => {$(
            for row in &mut summary.$field {
                row.identity = source.record_identity(&row.artifact_id)?;
            }
        )+};
    }
    bind!(
        journal_entries,
        login_records,
        bash_commands,
        apt_events,
        cron_jobs,
        sudo_events,
        system_configs,
        web_sites,
        web_access_logs,
        web_error_logs,
        web_findings,
        mysql_configs,
        mysql_logs,
        mysql_findings
    );
    Ok(())
}
