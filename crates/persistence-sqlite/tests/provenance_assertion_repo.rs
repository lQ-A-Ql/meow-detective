use domain::{
    evidence_lineage::{
        AssertionDefinition, AssertionSemanticVersion, Confidence, EvidenceRef, EvidenceScope,
        LineageRelationKind,
    },
    structure::{AcquisitionId, SourceRevisionContent},
};
use persistence_sqlite::{
    open_in_memory,
    repositories::{
        evidence_lineage_repo::{
            AssertionPublication, EvidenceLineageRepo, HeadExpectation, LineageRepoError,
            LineageRepoResult,
        },
        provenance_assertion_repo::{ProvenanceAssertionRecord, ProvenanceAssertionRepo},
        source_revision_repo::SourceRevisionRepo,
    },
    runner,
};
use rusqlite::{params, Connection};

fn database() -> Connection {
    let conn = open_in_memory().unwrap();
    runner::run_all(&conn).unwrap();
    conn.execute_batch(
        "INSERT INTO cases (id, name) VALUES ('case-prov', 'provenance');
         INSERT INTO data_sources (id, case_id, name, kind, source_path)
         VALUES ('source-prov', 'case-prov', 'provenance input', 'raw', 'input.raw');",
    )
    .unwrap();
    SourceRevisionRepo::new(&conn)
        .bind(
            "case-prov",
            "source-prov",
            &SourceRevisionContent::captured(
                AcquisitionId("capture-provenance".into()),
                1,
                None,
                "a".repeat(64),
            ),
            false,
        )
        .unwrap();
    conn
}

fn record() -> ProvenanceAssertionRecord {
    ProvenanceAssertionRecord {
        id: "assertion-1".to_string(),
        case_id: "case-prov".to_string(),
        subject_domain: "environment".to_string(),
        subject_id: "env:kubernetes:1".to_string(),
        relation_kind: "runs".to_string(),
        source_data_source_id: Some("source-prov".into()),
        source_file_id: Some("file-kubelet".to_string()),
        confidence: "candidate".to_string(),
        basis: "kubelet configuration and static pod manifest".to_string(),
        parser: "kubernetes-path-detector".to_string(),
        parser_version: "1".to_string(),
        content_digest: Some("a".repeat(64)),
        details_json: "{}".to_string(),
    }
}

fn version(conn: &Connection, record: &ProvenanceAssertionRecord) -> AssertionSemanticVersion {
    let source = SourceRevisionRepo::new(conn)
        .current("case-prov", "source-prov")
        .unwrap()
        .0;
    AssertionSemanticVersion::new(AssertionDefinition {
        case_id: record.case_id.clone(),
        logical_key: record.id.clone(),
        subject: EvidenceRef::source_revision(source).unwrap(),
        predicate: "native-topology-assertion".into(),
        scope: EvidenceScope::subject(),
        native_versions: vec![],
        fixed_inputs: vec![],
        support_groups: vec![],
        confidence: Confidence::Candidate,
        assessment_rule: "native-topology-evidence-v1".into(),
        parser_id: "linux.topology_projection".into(),
        parser_version: "1".into(),
        policy_version: "topology/1".into(),
        payload: serde_json::to_value(record).unwrap(),
    })
    .unwrap()
}

fn publish(conn: &Connection, version: &AssertionSemanticVersion, head: HeadExpectation<'_>) {
    EvidenceLineageRepo::new(conn)
        .publish(&AssertionPublication {
            version,
            relation: LineageRelationKind::Observation,
            head,
            actor_id: "system",
            projections: &[],
        })
        .unwrap();
}

fn project(
    conn: &Connection,
    version: &AssertionSemanticVersion,
    record: &ProvenanceAssertionRecord,
) -> LineageRepoResult<()> {
    let transaction = conn.unchecked_transaction()?;
    ProvenanceAssertionRepo::new(&transaction).project_version(&transaction, version, record)?;
    transaction.commit()?;
    Ok(())
}

fn insert_legacy(conn: &Connection, record: &ProvenanceAssertionRecord) {
    conn.execute(
        "INSERT INTO provenance_assertions (
            id,case_id,subject_domain,subject_id,relation_kind,source_data_source_id,
            source_file_id,confidence,basis,parser,parser_version,content_digest,details_json
         ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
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
            record.details_json,
        ],
    )
    .unwrap();
}

fn retained_versions(conn: &Connection) -> Vec<AssertionSemanticVersion> {
    let mut statement = conn
        .prepare(
            "SELECT version_id FROM provenance_assertion_versions
             WHERE case_id='case-prov'
                AND json_extract(version_json,'$.definition.predicate')
                    ='retained-legacy-projection-record'",
        )
        .unwrap();
    let ids = statement
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    ids.into_iter()
        .map(|id| {
            EvidenceLineageRepo::new(conn)
                .version("case-prov", &id)
                .unwrap()
                .unwrap()
                .version
        })
        .collect()
}

#[test]
fn provenance_assertion_records_preserve_parser_and_source_identity() {
    let conn = database();
    let record = record();
    let version = version(&conn, &record);
    publish(&conn, &version, HeadExpectation::Absent);
    let transaction = conn.unchecked_transaction().unwrap();
    let repo = ProvenanceAssertionRepo::new(&transaction);
    repo.project_version(&transaction, &version, &record)
        .unwrap();
    repo.project_version(&transaction, &version, &record)
        .unwrap();
    transaction.commit().unwrap();

    let row: (String, String, String, String) = conn
        .query_row(
            "SELECT subject_domain, subject_id, parser, parser_version
             FROM provenance_assertions WHERE id = 'assertion-1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    assert_eq!(
        row,
        (
            "environment".to_string(),
            "env:kubernetes:1".to_string(),
            "kubernetes-path-detector".to_string(),
            "1".to_string()
        )
    );
    let (source, details, count): (String, String, u64) = conn
        .query_row(
            "SELECT source_data_source_id,details_json,
            (SELECT COUNT(*) FROM provenance_assertions)
         FROM provenance_assertions WHERE id='assertion-1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(source, "source-prov");
    assert_eq!(count, 1);
    let details: serde_json::Value = serde_json::from_str(&details).unwrap();
    assert_eq!(
        details["assertionVersionId"],
        version.identity().version_id()
    );
}

#[test]
fn projection_requires_a_stored_version_with_the_exact_record_payload() {
    let conn = database();
    let record = record();
    let version = version(&conn, &record);
    assert!(matches!(
        project(&conn, &version, &record),
        Err(LineageRepoError::Conflict(_))
    ));
    publish(&conn, &version, HeadExpectation::Absent);
    let mut changed = record.clone();
    changed.subject_id = "another-environment".into();
    assert!(matches!(
        project(&conn, &version, &changed),
        Err(LineageRepoError::Binding(_))
    ));
    let count: u64 = conn
        .query_row("SELECT COUNT(*) FROM provenance_assertions", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn a_new_semantic_version_updates_the_projection_and_preserves_existing_links() {
    let conn = database();
    let original = record();
    let first = version(&conn, &original);
    publish(&conn, &first, HeadExpectation::Absent);
    project(&conn, &first, &original).unwrap();
    conn.execute(
        "INSERT INTO analysis_object_links (
            analysis_object_id,analysis_kind,relation_kind,provenance_assertion_id
         ) VALUES ('artifact-1','artifact','supported_by','assertion-1')",
        [],
    )
    .unwrap();
    let mut updated = original.clone();
    updated.basis = "additional source-local configuration".into();
    updated.details_json = r#"{"path":"/etc/kubernetes/kubelet.conf"}"#.into();
    let second = version(&conn, &updated);
    assert_ne!(first.identity(), second.identity());
    publish(&conn, &second, HeadExpectation::Version(first.identity()));
    let transaction = conn.unchecked_transaction().unwrap();
    ProvenanceAssertionRepo::new(&transaction)
        .project_version(&transaction, &second, &updated)
        .unwrap();
    transaction.commit().unwrap();
    assert!(matches!(
        project(&conn, &first, &original),
        Err(LineageRepoError::Conflict(_))
    ));
    let (basis, details): (String, String) = conn
        .query_row(
            "SELECT basis,details_json FROM provenance_assertions WHERE id='assertion-1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(basis, updated.basis);
    let details: serde_json::Value = serde_json::from_str(&details).unwrap();
    assert_eq!(details["path"], "/etc/kubernetes/kubelet.conf");
    assert_eq!(
        details["assertionVersionId"],
        second.identity().version_id()
    );
    let links: u64 = conn
        .query_row(
            "SELECT COUNT(*) FROM analysis_object_links
         WHERE provenance_assertion_id='assertion-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(links, 1);
    assert_eq!(
        EvidenceLineageRepo::new(&conn)
            .version("case-prov", first.identity().version_id())
            .unwrap()
            .unwrap()
            .version,
        first
    );
}

#[test]
fn legacy_projection_content_is_retained_once_without_historical_execution_claims() {
    let conn = database();
    let mut legacy = record();
    legacy.basis = "previously stored configuration observation".into();
    legacy.details_json = r#"{"path":"/etc/kubernetes/old.conf","note":"retained"}"#.into();
    legacy.parser_version = "historical-parser-version".into();
    insert_legacy(&conn, &legacy);
    let created_at: String = conn
        .query_row(
            "SELECT created_at FROM provenance_assertions WHERE id='assertion-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let mut current = record();
    let first = version(&conn, &current);
    publish(&conn, &first, HeadExpectation::Absent);
    project(&conn, &first, &current).unwrap();
    let retained = retained_versions(&conn);
    assert_eq!(retained.len(), 1);
    let saved = &retained[0];
    let definition = saved.definition();
    assert_eq!(
        definition.subject.assertion_identity(),
        Some(first.identity())
    );
    assert!(definition.subject.source().is_none());
    assert_eq!(definition.parser_id, "legacy-topology-projection");
    assert_eq!(definition.confidence, Confidence::Candidate);
    assert!(definition.native_versions.is_empty());
    assert!(definition.fixed_inputs.is_empty());
    assert!(definition.support_groups.is_empty());
    assert_eq!(
        definition.payload["legacyRecord"],
        serde_json::to_value(&legacy).unwrap()
    );
    assert_eq!(definition.payload["legacyCreatedAt"], created_at);
    assert_eq!(
        definition.payload["recordedAtPublication"],
        serde_json::to_value(first.identity()).unwrap()
    );
    assert_eq!(definition.payload["historicalBinding"]["status"], "unknown");
    assert!(definition.payload["historicalBinding"]["sourceRevision"].is_null());
    assert!(definition.payload["historicalBinding"]["receipt"].is_null());
    assert_eq!(
        EvidenceLineageRepo::new(&conn)
            .head("case-prov", saved.identity().logical_key())
            .unwrap()
            .unwrap()
            .identity,
        *saved.identity()
    );
    project(&conn, &first, &current).unwrap();
    current.basis = "current publication with additional observations".into();
    let second = version(&conn, &current);
    publish(&conn, &second, HeadExpectation::Version(first.identity()));
    project(&conn, &second, &current).unwrap();
    assert_eq!(retained_versions(&conn), retained);
    let counts: (u64, u64, u64, u64) = conn
        .query_row(
            "SELECT (SELECT COUNT(*) FROM source_revisions),
                (SELECT COUNT(*) FROM execution_evidence_links),
                (SELECT COUNT(*) FROM structure_receipt_bodies),
                (SELECT COUNT(*) FROM lineage_generation_receipts)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    assert_eq!(counts, (1, 0, 0, 0));
}

#[test]
fn abandoning_the_projection_transaction_preserves_legacy_content_and_its_version_boundary() {
    let conn = database();
    let mut legacy = record();
    legacy.basis = "stored legacy configuration".into();
    legacy.details_json = r#"{"path":"/etc/kubernetes/previous.conf"}"#.into();
    insert_legacy(&conn, &legacy);
    let current = record();
    let current_version = version(&conn, &current);
    publish(&conn, &current_version, HeadExpectation::Absent);
    {
        let transaction = conn.unchecked_transaction().unwrap();
        ProvenanceAssertionRepo::new(&transaction)
            .project_version(&transaction, &current_version, &current)
            .unwrap();
        assert_eq!(retained_versions(&transaction).len(), 1);
    }
    assert!(retained_versions(&conn).is_empty());
    let (basis, details): (String, String) = conn
        .query_row(
            "SELECT basis,details_json FROM provenance_assertions WHERE id='assertion-1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(basis, legacy.basis);
    assert_eq!(details, legacy.details_json);
    assert_eq!(
        EvidenceLineageRepo::new(&conn)
            .head("case-prov", current_version.identity().logical_key())
            .unwrap()
            .unwrap()
            .identity,
        *current_version.identity()
    );
}

#[test]
fn removing_an_obsolete_projection_retains_its_content_under_the_publication_assertion() {
    let conn = database();
    let mut legacy = record();
    legacy.basis = "obsolete source-local configuration".into();
    legacy.details_json = r#"{"path":"/etc/kubernetes/obsolete.conf"}"#.into();
    insert_legacy(&conn, &legacy);
    let mut current = record();
    current.id = "current-observation".into();
    let publication = version(&conn, &current);
    publish(&conn, &publication, HeadExpectation::Absent);
    let transaction = conn.unchecked_transaction().unwrap();
    let repo = ProvenanceAssertionRepo::new(&transaction);
    repo.retain_legacy_projection(&transaction, &publication, &legacy.id)
        .unwrap();
    repo.retain_legacy_projection(&transaction, &publication, &legacy.id)
        .unwrap();
    assert_eq!(retained_versions(&transaction).len(), 1);
    transaction
        .execute(
            "DELETE FROM provenance_assertions WHERE id=?1",
            [&legacy.id],
        )
        .unwrap();
    transaction.commit().unwrap();
    let retained = retained_versions(&conn);
    assert_eq!(retained.len(), 1);
    assert_eq!(
        retained[0].definition().subject.assertion_identity(),
        Some(publication.identity())
    );
    assert_eq!(
        retained[0].definition().payload["legacyRecord"],
        serde_json::to_value(&legacy).unwrap()
    );
    let remaining: u64 = conn
        .query_row(
            "SELECT COUNT(*) FROM provenance_assertions WHERE id=?1",
            [&legacy.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(remaining, 0);
    let transaction = conn.unchecked_transaction().unwrap();
    ProvenanceAssertionRepo::new(&transaction)
        .retain_legacy_projection(&transaction, &publication, &legacy.id)
        .unwrap();
    transaction.commit().unwrap();
    assert_eq!(retained_versions(&conn), retained);
}
