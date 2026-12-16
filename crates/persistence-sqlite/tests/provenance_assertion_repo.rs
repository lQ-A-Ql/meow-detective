use domain::{
    evidence_lineage::{
        AssertionDefinition, AssertionSemanticVersion, Confidence, EvidenceRef, EvidenceScope,
        LineageRelationKind,
    },
    structure::{AcquisitionId, SourceRevisionContent},
};
use persistence_sqlite::{
    repositories::{
        evidence_lineage_repo::{
            AssertionPublication, EvidenceLineageRepo, HeadExpectation, LineageRepoError,
            LineageRepoResult,
        },
        provenance_assertion_repo::{ProvenanceAssertionRecord, ProvenanceAssertionRepo},
        source_revision_repo::SourceRevisionRepo,
    },
    test_fixtures::{insert_case, insert_source, provenance},
    CaseReadAccess, CaseReadSession, CaseWriteSession, CaseWriteTx,
};

fn database() -> (tempfile::TempDir, CaseWriteSession, CaseReadSession) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("case.db");
    let session = CaseWriteSession::open_or_create(&path).unwrap();
    session.run_migrations().unwrap();
    insert_case(&session, "case-prov", "provenance").unwrap();
    insert_source(
        &session,
        "case-prov",
        "source-prov",
        "provenance input",
        "raw",
        "input.raw",
    )
    .unwrap();
    SourceRevisionRepo::new(&session)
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
    let reader = CaseReadSession::open(&path).unwrap();
    (directory, session, reader)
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

fn version(
    session: &(impl CaseReadAccess + ?Sized),
    record: &ProvenanceAssertionRecord,
) -> AssertionSemanticVersion {
    let source = SourceRevisionRepo::new(session)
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

fn publish(
    session: &CaseWriteSession,
    version: &AssertionSemanticVersion,
    head: HeadExpectation<'_>,
) {
    EvidenceLineageRepo::new(session)
        .publish(&AssertionPublication {
            version,
            relation: LineageRelationKind::Observation,
            head,
            actor_id: "system",
            projections: &[],
        })
        .unwrap();
}

fn project_in_transaction(
    transaction: &CaseWriteTx<'_>,
    version: &AssertionSemanticVersion,
    record: &ProvenanceAssertionRecord,
) -> LineageRepoResult<()> {
    ProvenanceAssertionRepo::new(transaction).project_version(transaction, version, record)
}

fn project(
    session: &mut CaseWriteSession,
    version: &AssertionSemanticVersion,
    record: &ProvenanceAssertionRecord,
) -> LineageRepoResult<()> {
    session.with_immediate_tx(|transaction| project_in_transaction(transaction, version, record))
}

#[test]
fn provenance_assertion_records_preserve_parser_and_source_identity() {
    let (_directory, mut session, reader) = database();
    let record = record();
    let version = version(&reader, &record);
    publish(&session, &version, HeadExpectation::Absent);
    session
        .with_immediate_tx(|transaction| -> LineageRepoResult<()> {
            project_in_transaction(transaction, &version, &record)?;
            project_in_transaction(transaction, &version, &record)
        })
        .unwrap();

    let projected = provenance::projection_record(&reader, "assertion-1").unwrap();
    assert_eq!(
        (
            projected.subject_domain,
            projected.subject_id,
            projected.parser,
            projected.parser_version,
        ),
        (
            "environment".to_string(),
            "env:kubernetes:1".to_string(),
            "kubernetes-path-detector".to_string(),
            "1".to_string()
        )
    );
    assert_eq!(
        projected.source_data_source_id.as_deref(),
        Some("source-prov")
    );
    assert_eq!(provenance::projection_count(&reader).unwrap(), 1);
    let details: serde_json::Value = serde_json::from_str(&projected.details_json).unwrap();
    assert_eq!(
        details["assertionVersionId"],
        version.identity().version_id()
    );
}

#[test]
fn projection_requires_a_stored_version_with_the_exact_record_payload() {
    let (_directory, mut session, reader) = database();
    let record = record();
    let version = version(&reader, &record);
    assert!(matches!(
        project(&mut session, &version, &record),
        Err(LineageRepoError::Conflict(_))
    ));
    publish(&session, &version, HeadExpectation::Absent);
    let mut changed = record.clone();
    changed.subject_id = "another-environment".into();
    assert!(matches!(
        project(&mut session, &version, &changed),
        Err(LineageRepoError::Binding(_))
    ));
    assert_eq!(provenance::projection_count(&reader).unwrap(), 0);
}

#[test]
fn a_new_semantic_version_updates_the_projection_and_preserves_existing_links() {
    let (_directory, mut session, reader) = database();
    let original = record();
    let first = version(&reader, &original);
    publish(&session, &first, HeadExpectation::Absent);
    project(&mut session, &first, &original).unwrap();
    provenance::insert_artifact_support_link(&session, "artifact-1", "assertion-1").unwrap();
    let mut updated = original.clone();
    updated.basis = "additional source-local configuration".into();
    updated.details_json = r#"{"path":"/etc/kubernetes/kubelet.conf"}"#.into();
    let second = version(&reader, &updated);
    assert_ne!(first.identity(), second.identity());
    publish(
        &session,
        &second,
        HeadExpectation::Version(first.identity()),
    );
    project(&mut session, &second, &updated).unwrap();
    assert!(matches!(
        project(&mut session, &first, &original),
        Err(LineageRepoError::Conflict(_))
    ));
    let projected = provenance::projection_record(&reader, "assertion-1").unwrap();
    assert_eq!(projected.basis, updated.basis);
    let details: serde_json::Value = serde_json::from_str(&projected.details_json).unwrap();
    assert_eq!(details["path"], "/etc/kubernetes/kubelet.conf");
    assert_eq!(
        details["assertionVersionId"],
        second.identity().version_id()
    );
    assert_eq!(
        provenance::analysis_link_count(&reader, "assertion-1").unwrap(),
        1
    );
    assert_eq!(
        EvidenceLineageRepo::new(&reader)
            .version("case-prov", first.identity().version_id())
            .unwrap()
            .unwrap()
            .version,
        first
    );
}

#[test]
fn abandoning_projection_update_preserves_the_published_version_and_original_record() {
    let (_directory, mut session, reader) = database();
    let original = record();
    let first = version(&reader, &original);
    publish(&session, &first, HeadExpectation::Absent);
    project(&mut session, &first, &original).unwrap();
    let before = provenance::projection_record(&reader, "assertion-1")
        .unwrap()
        .details_json;
    let mut updated = original.clone();
    updated.basis = "additional source-local configuration".into();
    let second = version(&reader, &updated);
    let abandoned = session.with_immediate_tx(|transaction| -> LineageRepoResult<()> {
        EvidenceLineageRepo::new(transaction).publish_in_transaction(
            transaction,
            &AssertionPublication {
                version: &second,
                relation: LineageRelationKind::Observation,
                head: HeadExpectation::Version(first.identity()),
                actor_id: "system",
                projections: &[],
            },
        )?;
        project_in_transaction(transaction, &second, &updated)?;
        Err(LineageRepoError::Invalid("abandon projection update"))
    });
    assert!(matches!(
        abandoned,
        Err(LineageRepoError::Invalid("abandon projection update"))
    ));
    let projected = provenance::projection_record(&reader, "assertion-1").unwrap();
    assert_eq!(
        (projected.basis, projected.details_json),
        (original.basis, before)
    );
    assert_eq!(
        EvidenceLineageRepo::new(&reader)
            .head("case-prov", first.identity().logical_key())
            .unwrap()
            .unwrap()
            .identity,
        *first.identity()
    );
    assert!(EvidenceLineageRepo::new(&reader)
        .version("case-prov", second.identity().version_id())
        .unwrap()
        .is_none());
}
