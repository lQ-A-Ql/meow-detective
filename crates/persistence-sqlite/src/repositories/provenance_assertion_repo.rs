use domain::evidence_lineage::AssertionSemanticVersion;
use rusqlite::{params, Connection, Transaction};

use super::evidence_lineage_repo::{LineageRepoError, LineageRepoResult};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProvenanceAssertionRecord {
    pub id: String,
    pub case_id: String,
    pub subject_domain: String,
    pub subject_id: String,
    pub relation_kind: String,
    pub source_data_source_id: Option<String>,
    pub source_file_id: Option<String>,
    pub confidence: String,
    pub basis: String,
    pub parser: String,
    pub parser_version: String,
    pub content_digest: Option<String>,
    pub details_json: String,
}

pub struct ProvenanceAssertionRepo<'a, M: crate::CaseAccessMode = crate::ReadOnly> {
    conn: &'a Connection,
    mode: std::marker::PhantomData<M>,
}

impl<'a, M: crate::CaseAccessMode> ProvenanceAssertionRepo<'a, M> {
    pub fn new(session: &'a (impl crate::CaseReadAccess<Mode = M> + ?Sized)) -> Self {
        Self::from_conn(crate::session::read_conn(session))
    }

    pub(crate) fn from_conn(conn: &'a Connection) -> Self {
        Self {
            conn,
            mode: std::marker::PhantomData,
        }
    }
    pub fn project_version(
        &self,
        transaction: &crate::CaseWriteTx<'_>,
        version: &AssertionSemanticVersion,
        record: &ProvenanceAssertionRecord,
    ) -> LineageRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        let transaction = transaction.transaction();
        self.require_transaction(transaction)?;
        self.require_record_binding(version, record)?;
        let identity = version.identity();
        let mut details: serde_json::Value = serde_json::from_str(&record.details_json)?;
        details
            .as_object_mut()
            .ok_or(LineageRepoError::Invalid("topology assertion details"))?
            .insert("assertionVersionId".into(), identity.version_id().into());
        let changed = self.conn.execute(
            "INSERT INTO provenance_assertions (
                id, case_id, subject_domain, subject_id, relation_kind,
                source_data_source_id, source_file_id, confidence, basis, parser,
                parser_version, content_digest, details_json
             ) SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13
             WHERE EXISTS (
                SELECT 1 FROM provenance_assertion_versions AS version
                JOIN provenance_assertion_heads AS head
                  ON head.case_id=version.case_id AND head.logical_key=version.logical_key
                 AND head.version_id=version.version_id
                WHERE version.case_id=?2 AND version.version_id=?14
                  AND version.logical_key=?15 AND version.content_sha256=?16)
             ON CONFLICT(id) DO UPDATE SET
                source_data_source_id=excluded.source_data_source_id,
                source_file_id=excluded.source_file_id, confidence=excluded.confidence,
                basis=excluded.basis, parser=excluded.parser,
                parser_version=excluded.parser_version, content_digest=excluded.content_digest,
                details_json=excluded.details_json
             WHERE provenance_assertions.case_id=excluded.case_id
                AND provenance_assertions.subject_domain=excluded.subject_domain
                AND provenance_assertions.subject_id=excluded.subject_id
                AND provenance_assertions.relation_kind=excluded.relation_kind",
            params![
                record.id,
                record.case_id,
                record.subject_domain,
                record.subject_id,
                record.relation_kind,
                record.source_data_source_id,
                record.source_file_id,
                record.confidence,
                record.basis,
                record.parser,
                record.parser_version,
                record.content_digest,
                serde_json::to_string(&details)?,
                identity.version_id(),
                identity.logical_key(),
                version.content_sha256(),
            ],
        )?;
        if changed != 1 {
            return Err(LineageRepoError::Conflict(
                "topology assertion projection admission",
            ));
        }
        Ok(())
    }

    fn require_record_binding(
        &self,
        version: &AssertionSemanticVersion,
        record: &ProvenanceAssertionRecord,
    ) -> LineageRepoResult<()> {
        let identity = version.identity();
        if record.case_id != identity.case_id()
            || version.definition().predicate != "native-topology-assertion"
            || version.definition().payload != serde_json::to_value(record)?
        {
            return Err(LineageRepoError::Binding("topology assertion projection"));
        }
        if let Some(source_id) = &record.source_data_source_id {
            if version
                .definition()
                .subject
                .source()
                .map(|source| &source.source_id)
                != Some(source_id)
            {
                return Err(LineageRepoError::Binding("topology assertion source"));
            }
        }
        Ok(())
    }

    fn require_transaction(&self, transaction: &Transaction<'_>) -> LineageRepoResult<()> {
        if self.conn.is_autocommit() || !std::ptr::eq(self.conn, &**transaction) {
            return Err(LineageRepoError::Invalid(
                "projection transaction connection",
            ));
        }
        Ok(())
    }
}
