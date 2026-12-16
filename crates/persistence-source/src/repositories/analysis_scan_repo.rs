use persistence_sqlite::DbResult;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::BTreeSet;
use std::marker::PhantomData;

use crate::session::{
    ReadOnly, SourceAccessMode, SourceReadAccess, SourceReadRef, SourceWriteMode, SourceWriteRef,
};

mod codec;

use codec::{
    decode_complete_scan, decode_diagnostic_scan, decode_scan, encode_complete_scan,
    encode_diagnostic_scan, encode_scan,
};

const CLEAN_SCAN_KEY_PREFIX: &str = "analysis_candidate_scan:clean:";
const DIAGNOSTIC_SCAN_KEY_PREFIX: &str = "analysis_candidate_scan:diagnostic:";
const COMPLETE_SCAN_KEY_PREFIX: &str = "analysis_candidate_scan:complete:";
pub const ANALYSIS_SCAN_REVISION_KEY: &str = "analysis-candidate-scan:revision:v1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanAnalysisCandidateScan {
    pub source_object_id: String,
    pub capability_key: String,
    pub extractor_version: String,
    pub source_size: u64,
    pub content_identity: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticAnalysisCandidateScan {
    pub source_object_id: String,
    pub capability_key: String,
    pub extractor_version: String,
    pub source_size: u64,
    pub content_identity: String,
    pub warnings: Vec<String>,
    pub diagnostic_counts: [u64; 5],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompleteAnalysisCandidateScan {
    pub source_object_id: String,
    pub capability_key: String,
    pub extractor_version: String,
    pub source_size: u64,
    pub content_identity: String,
    pub artifact_count: u64,
    pub timeline_event_count: u64,
    pub output_digest: String,
    pub warnings: Vec<String>,
    pub diagnostic_counts: [u64; 5],
}

pub struct AnalysisScanRepo<'a, M: SourceAccessMode = ReadOnly> {
    conn: &'a Connection,
    _mode: PhantomData<M>,
}

impl<'a, M: SourceAccessMode> AnalysisScanRepo<'a, M> {
    pub fn new(session: &'a (impl SourceReadAccess<Mode = M> + ?Sized)) -> Self {
        Self {
            conn: crate::session::read_conn(session),
            _mode: PhantomData,
        }
    }

    pub fn storage_available(&self) -> DbResult<bool> {
        self.source_meta_available()
    }

    pub fn is_clean(
        &self,
        source_object_id: &str,
        capability_key: &str,
        extractor_version: &str,
        source_size: u64,
        content_identity: &str,
    ) -> DbResult<bool> {
        if !self.source_meta_available()? {
            return Ok(false);
        }
        let key = clean_scan_key(source_object_id, capability_key, extractor_version);
        let value = self
            .conn
            .query_row(
                "SELECT value FROM source_meta WHERE key = ?1",
                [key],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        let Some(value) = value else {
            return Ok(false);
        };
        let stored = decode_scan(&value)?;
        Ok(stored.source_object_id == source_object_id
            && stored.capability_key == capability_key
            && stored.extractor_version == extractor_version
            && stored.source_size == source_size
            && stored.content_identity == content_identity)
    }
}

impl<M: SourceWriteMode> AnalysisScanRepo<'_, M> {
    pub fn insert_clean_batch(&self, scans: &[CleanAnalysisCandidateScan]) -> DbResult<()> {
        self.insert_checkpoint_batch(scans, &[])
    }

    pub fn insert_diagnostic_batch(
        &self,
        scans: &[DiagnosticAnalysisCandidateScan],
    ) -> DbResult<()> {
        self.insert_checkpoint_batch(&[], scans)
    }

    pub fn insert_checkpoint_batch(
        &self,
        clean_scans: &[CleanAnalysisCandidateScan],
        diagnostic_scans: &[DiagnosticAnalysisCandidateScan],
    ) -> DbResult<()> {
        self.insert_all_checkpoint_batch(clean_scans, diagnostic_scans, &[])
    }

    pub fn insert_all_checkpoint_batch(
        &self,
        clean_scans: &[CleanAnalysisCandidateScan],
        diagnostic_scans: &[DiagnosticAnalysisCandidateScan],
        complete_scans: &[CompleteAnalysisCandidateScan],
    ) -> DbResult<()> {
        if (clean_scans.is_empty() && diagnostic_scans.is_empty() && complete_scans.is_empty())
            || !self.source_meta_available()?
        {
            return Ok(());
        }
        let transaction = crate::detail::AtomicWrite::new(self.conn)?;
        AnalysisScanRepo::new(&SourceWriteRef::new(&transaction))
            .insert_all_checkpoint_batch_in_transaction(
                clean_scans,
                diagnostic_scans,
                complete_scans,
            )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn insert_all_checkpoint_batch_in_transaction(
        &self,
        clean_scans: &[CleanAnalysisCandidateScan],
        diagnostic_scans: &[DiagnosticAnalysisCandidateScan],
        complete_scans: &[CompleteAnalysisCandidateScan],
    ) -> DbResult<bool> {
        if !self.source_meta_available()? {
            return Ok(false);
        }
        if clean_scans.is_empty() && diagnostic_scans.is_empty() && complete_scans.is_empty() {
            return Ok(false);
        }
        self.clear_superseded_checkpoint_variants(clean_scans, diagnostic_scans, complete_scans)?;
        let mut statement = self.conn.prepare_cached(
            "INSERT INTO source_meta (key, value)
             VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )?;
        for scan in clean_scans {
            statement.execute(params![
                clean_scan_key(
                    &scan.source_object_id,
                    &scan.capability_key,
                    &scan.extractor_version
                ),
                encode_scan(scan),
            ])?;
        }
        for scan in diagnostic_scans {
            statement.execute(params![
                diagnostic_scan_key(
                    &scan.source_object_id,
                    &scan.capability_key,
                    &scan.extractor_version
                ),
                encode_diagnostic_scan(scan),
            ])?;
        }
        for scan in complete_scans {
            statement.execute(params![
                complete_scan_key(
                    &scan.source_object_id,
                    &scan.capability_key,
                    &scan.extractor_version
                ),
                encode_complete_scan(scan),
            ])?;
        }
        let source = SourceWriteRef::new(self.conn);
        crate::repositories::source_meta_repo::SourceMetaRepo::new(&source)
            .bump_revision(ANALYSIS_SCAN_REVISION_KEY)?;
        Ok(true)
    }

    fn clear_superseded_checkpoint_variants(
        &self,
        clean_scans: &[CleanAnalysisCandidateScan],
        diagnostic_scans: &[DiagnosticAnalysisCandidateScan],
        complete_scans: &[CompleteAnalysisCandidateScan],
    ) -> DbResult<()> {
        let mut identities = BTreeSet::new();
        for scan in clean_scans {
            identities.insert((
                scan.source_object_id.as_str(),
                scan.capability_key.as_str(),
                scan.extractor_version.as_str(),
            ));
        }
        for scan in diagnostic_scans {
            identities.insert((
                scan.source_object_id.as_str(),
                scan.capability_key.as_str(),
                scan.extractor_version.as_str(),
            ));
        }
        for scan in complete_scans {
            identities.insert((
                scan.source_object_id.as_str(),
                scan.capability_key.as_str(),
                scan.extractor_version.as_str(),
            ));
        }
        let mut statement = self
            .conn
            .prepare_cached("DELETE FROM source_meta WHERE key IN (?1, ?2, ?3)")?;
        for (source_object_id, capability_key, extractor_version) in identities {
            statement.execute(params![
                clean_scan_key(source_object_id, capability_key, extractor_version),
                diagnostic_scan_key(source_object_id, capability_key, extractor_version),
                complete_scan_key(source_object_id, capability_key, extractor_version),
            ])?;
        }
        Ok(())
    }
}

impl<M: SourceAccessMode> AnalysisScanRepo<'_, M> {
    pub fn list_clean_for_version(
        &self,
        extractor_version: &str,
    ) -> DbResult<Vec<CleanAnalysisCandidateScan>> {
        if !self.source_meta_available()? {
            return Ok(Vec::new());
        }
        let mut statement = self.conn.prepare(
            "SELECT value
             FROM source_meta
             WHERE key LIKE ?1
             ORDER BY key ASC",
        )?;
        let prefix = version_key_prefix(CLEAN_SCAN_KEY_PREFIX, extractor_version);
        let rows = statement.query_map([format!("{prefix}%")], |row| row.get::<_, String>(0))?;
        rows.map(|row| decode_scan(&row?)).collect()
    }

    pub fn list_diagnostics_for_version(
        &self,
        extractor_version: &str,
    ) -> DbResult<Vec<DiagnosticAnalysisCandidateScan>> {
        if !self.source_meta_available()? {
            return Ok(Vec::new());
        }
        let mut statement = self.conn.prepare(
            "SELECT value
             FROM source_meta
             WHERE key LIKE ?1
             ORDER BY key ASC",
        )?;
        let prefix = version_key_prefix(DIAGNOSTIC_SCAN_KEY_PREFIX, extractor_version);
        let rows = statement.query_map([format!("{prefix}%")], |row| row.get::<_, String>(0))?;
        rows.map(|row| decode_diagnostic_scan(&row?)).collect()
    }

    pub fn list_complete_for_version(
        &self,
        extractor_version: &str,
    ) -> DbResult<Vec<CompleteAnalysisCandidateScan>> {
        if !self.source_meta_available()? {
            return Ok(Vec::new());
        }
        let mut statement = self.conn.prepare(
            "SELECT value
             FROM source_meta
             WHERE key LIKE ?1
             ORDER BY key ASC",
        )?;
        let prefix = version_key_prefix(COMPLETE_SCAN_KEY_PREFIX, extractor_version);
        let rows = statement.query_map([format!("{prefix}%")], |row| row.get::<_, String>(0))?;
        rows.map(|row| decode_complete_scan(&row?)).collect()
    }

    pub fn revision(&self) -> DbResult<u64> {
        crate::repositories::source_meta_repo::SourceMetaRepo::new(&SourceReadRef::new(self.conn))
            .read_revision(ANALYSIS_SCAN_REVISION_KEY)
    }

    fn source_meta_available(&self) -> DbResult<bool> {
        self.conn
            .query_row(
                "SELECT COUNT(*) > 0
                 FROM sqlite_master
                 WHERE type = 'table' AND name = 'source_meta'",
                [],
                |row| row.get(0),
            )
            .map_err(Into::into)
    }
}

fn version_key_prefix(key_prefix: &str, extractor_version: &str) -> String {
    format!(
        "{key_prefix}{}:{extractor_version}:",
        extractor_version.len()
    )
}

fn clean_scan_key(source_object_id: &str, capability_key: &str, extractor_version: &str) -> String {
    format!(
        "{}{}:{capability_key}:{}:{source_object_id}",
        version_key_prefix(CLEAN_SCAN_KEY_PREFIX, extractor_version),
        capability_key.len(),
        source_object_id.len()
    )
}

fn diagnostic_scan_key(
    source_object_id: &str,
    capability_key: &str,
    extractor_version: &str,
) -> String {
    format!(
        "{}{}:{capability_key}:{}:{source_object_id}",
        version_key_prefix(DIAGNOSTIC_SCAN_KEY_PREFIX, extractor_version),
        capability_key.len(),
        source_object_id.len()
    )
}

fn complete_scan_key(
    source_object_id: &str,
    capability_key: &str,
    extractor_version: &str,
) -> String {
    format!(
        "{}{}:{capability_key}:{}:{source_object_id}",
        version_key_prefix(COMPLETE_SCAN_KEY_PREFIX, extractor_version),
        capability_key.len(),
        source_object_id.len()
    )
}
