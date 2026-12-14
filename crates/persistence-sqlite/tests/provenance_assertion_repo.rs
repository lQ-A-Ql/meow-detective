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
use rusqlite::Connection;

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
fn abandoning_projection_update_preserves_the_published_version_and_original_record() {
    let conn = database();
    let original = record();
    let first = version(&conn, &original);
    publish(&conn, &first, HeadExpectation::Absent);
    project(&conn, &first, &original).unwrap();
    let before: String = conn
        .query_row(
            "SELECT details_json FROM provenance_assertions WHERE id='assertion-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let mut updated = original.clone();
    updated.basis = "additional source-local configuration".into();
    let second = version(&conn, &updated);
    {
        let transaction = conn.unchecked_transaction().unwrap();
        EvidenceLineageRepo::new(&transaction)
            .publish_in_transaction(
                &transaction,
                &AssertionPublication {
                    version: &second,
                    relation: LineageRelationKind::Observation,
                    head: HeadExpectation::Version(first.identity()),
                    actor_id: "system",
                    projections: &[],
                },
            )
            .unwrap();
        ProvenanceAssertionRepo::new(&transaction)
            .project_version(&transaction, &second, &updated)
            .unwrap();
    }
    let actual: (String, String) = conn
        .query_row(
            "SELECT basis,details_json FROM provenance_assertions WHERE id='assertion-1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(actual, (original.basis, before));
    assert_eq!(
        EvidenceLineageRepo::new(&conn)
            .head("case-prov", first.identity().logical_key())
            .unwrap()
            .unwrap()
            .identity,
        *first.identity()
    );
    assert!(EvidenceLineageRepo::new(&conn)
        .version("case-prov", second.identity().version_id())
        .unwrap()
        .is_none());
}
