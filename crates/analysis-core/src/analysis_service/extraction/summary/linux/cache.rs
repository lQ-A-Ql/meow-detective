use crate::analysis_service::error::AnalysisServiceError;
use crate::analysis_service::AnalysisQuerySource;
use domain::analysis_query::LinuxArtifactSummaryDto;
use persistence_source::repositories::analysis_scan_repo::AnalysisScanRepo;
use persistence_source::store::meta;
use persistence_source::SourceWriteSession;
use serde::{de::DeserializeOwned, Serialize};

const CACHE_SCHEMA_VERSION: u32 = 3;

#[derive(Debug, Clone, Copy)]
pub(super) struct LinuxSummaryRevisions {
    artifact: u64,
    analysis: u64,
}

impl LinuxSummaryRevisions {
    pub(super) fn load(conn: &dyn AnalysisQuerySource) -> Result<Self, AnalysisServiceError> {
        Ok(Self {
            artifact: conn.artifacts().cursor_revision()?,
            analysis: AnalysisScanRepo::new(&conn.connection()).revision()?,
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
    conn: &mut SourceWriteSession,
    revisions: LinuxSummaryRevisions,
    value: &T,
) -> Result<(), AnalysisServiceError> {
    let key = static_key(conn, revisions)?;
    write(conn, key, value)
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
    conn: &mut SourceWriteSession,
    revisions: LinuxSummaryRevisions,
    offset: u64,
    limit: u32,
    value: &T,
) -> Result<(), AnalysisServiceError> {
    let key = page_key(conn, revisions, offset, limit)?;
    write(conn, key, value)
}

fn static_key(
    conn: &dyn AnalysisQuerySource,
    revisions: LinuxSummaryRevisions,
) -> Result<Vec<u8>, AnalysisServiceError> {
    let source_id = source_id(conn)?;
    meta::linux_summary_static_key(
        CACHE_SCHEMA_VERSION,
        &source_id,
        revisions.artifact,
        revisions.analysis,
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
    meta::linux_summary_page_key(
        CACHE_SCHEMA_VERSION,
        &source_id,
        revisions.artifact,
        revisions.analysis,
        offset,
        limit,
    )
    .map_err(|error| AnalysisServiceError::Other(error.to_string()))
}

fn source_id(conn: &dyn AnalysisQuerySource) -> Result<String, AnalysisServiceError> {
    persistence_source::control::identity::source_id(&conn.connection())?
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
    conn: &mut SourceWriteSession,
    key: Vec<u8>,
    value: &T,
) -> Result<(), AnalysisServiceError> {
    let Some(store) = persistence_source::runtime::open_store_for_write(conn)? else {
        return Err(AnalysisServiceError::InvalidInput(
            "source detail storage is missing".into(),
        ));
    };
    let value = serde_json::to_vec(value).map_err(|error| {
        AnalysisServiceError::Other(format!("encode Linux summary cache: {error}"))
    })?;
    meta::write_summary_cache_raw(&store, key, value)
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
