use domain::evidence_lineage::{
    AssertionDefinition, AssertionSemanticVersion, Confidence, EvidenceRef, EvidenceScope,
    LineageRelationKind,
};
use domain::structure::canonical_identity;
use rusqlite::{params, Connection, OptionalExtension, Transaction};

use super::evidence_lineage_repo::{
    AssertionPublication, EvidenceLineageRepo, HeadExpectation, LineageRepoError, LineageRepoResult,
};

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

pub struct ProvenanceAssertionRepo<'a> {
    conn: &'a Connection,
}

impl<'a> ProvenanceAssertionRepo<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }
    pub fn project_version(
        &self,
        transaction: &Transaction<'_>,
        version: &AssertionSemanticVersion,
        record: &ProvenanceAssertionRecord,
    ) -> LineageRepoResult<()> {
        self.require_transaction(transaction)?;
        self.require_record_binding(version, record)?;
        let legacy = self.read_projection(&record.id)?;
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
        if let Some(legacy) = legacy {
            self.retain_legacy_record(transaction, version, &legacy)?;
        }
        Ok(())
    }

    pub fn retain_legacy_projection(
        &self,
        transaction: &Transaction<'_>,
        publication: &AssertionSemanticVersion,
        record_id: &str,
    ) -> LineageRepoResult<()> {
        self.require_transaction(transaction)?;
        let Some(legacy) = self.read_projection(record_id)? else {
            return Ok(());
        };
        self.retain_legacy_record(transaction, publication, &legacy)
    }

    fn retain_legacy_record(
        &self,
        transaction: &Transaction<'_>,
        publication: &AssertionSemanticVersion,
        record: &(ProvenanceAssertionRecord, String),
    ) -> LineageRepoResult<()> {
        let (legacy, created_at) = record;
        let details: serde_json::Value = serde_json::from_str(&legacy.details_json)?;
        match details.get("assertionVersionId") {
            None | Some(serde_json::Value::Null) => {}
            Some(serde_json::Value::String(id)) if !id.is_empty() => return Ok(()),
            Some(_) => return Err(LineageRepoError::Invalid("projection version reference")),
        }
        let version = AssertionSemanticVersion::new(AssertionDefinition {
            case_id: legacy.case_id.clone(),
            logical_key: canonical_identity(
                "retained-legacy-projection-record-v1",
                &(&legacy.case_id, &legacy.id),
            )?,
            subject: EvidenceRef::assertion(publication.identity().clone())?,
            predicate: "retained-legacy-projection-record".into(),
            scope: EvidenceScope::subject(),
            native_versions: vec![],
            fixed_inputs: vec![],
            support_groups: vec![],
            confidence: Confidence::Candidate,
            assessment_rule: "retained-legacy-projection-record-v1".into(),
            parser_id: "legacy-topology-projection".into(),
            parser_version: "1".into(),
            policy_version: "legacy-topology-projection/1".into(),
            payload: serde_json::json!({
                "legacyRecord":legacy,
                "legacyCreatedAt":created_at,
                "recordedAtPublication":publication.identity(),
                "historicalBinding":{
                    "status":"unknown","sourceRevision":null,"receipt":null,
                },
            }),
        })?;
        let repository = EvidenceLineageRepo::new(transaction);
        repository.publish_in_transaction(
            transaction,
            &AssertionPublication {
                version: &version,
                relation: LineageRelationKind::Observation,
                head: HeadExpectation::Absent,
                actor_id: "system",
                projections: &[],
            },
        )?;
        Ok(())
    }

    fn read_projection(
        &self,
        record_id: &str,
    ) -> LineageRepoResult<Option<(ProvenanceAssertionRecord, String)>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id,case_id,subject_domain,subject_id,relation_kind,
                source_data_source_id,source_file_id,confidence,basis,parser,
                parser_version,content_digest,details_json,created_at
             FROM provenance_assertions WHERE id=?1",
                [record_id],
                |row| {
                    Ok((
                        ProvenanceAssertionRecord {
                            id: row.get(0)?,
                            case_id: row.get(1)?,
                            subject_domain: row.get(2)?,
                            subject_id: row.get(3)?,
                            relation_kind: row.get(4)?,
                            source_data_source_id: row.get(5)?,
                            source_file_id: row.get(6)?,
                            confidence: row.get(7)?,
                            basis: row.get(8)?,
                            parser: row.get(9)?,
                            parser_version: row.get(10)?,
                            content_digest: row.get(11)?,
                            details_json: row.get(12)?,
                        },
                        row.get(13)?,
                    ))
                },
            )
            .optional()?)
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
