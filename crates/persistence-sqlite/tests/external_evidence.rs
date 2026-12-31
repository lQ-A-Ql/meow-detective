use domain::external_evidence::{
    ExternalAcquisitionContext, ExternalEvidenceKind, ExternalEvidenceManifest,
    ExternalEvidenceMember, ExternalEvidenceMode, ExternalEvidenceProvider,
};
use persistence_sqlite::{
    repositories::{AuditRepo, ExternalEvidenceRepo},
    test_fixtures::insert_case,
    CaseWriteSession,
};

fn manifest() -> ExternalEvidenceManifest {
    ExternalEvidenceManifest {
        schema_version: 1,
        set_id: "cloud-set".into(),
        provider: ExternalEvidenceProvider::Gcp,
        kind: ExternalEvidenceKind::GcpAudit,
        mode: ExternalEvidenceMode::OfflineExport,
        context: ExternalAcquisitionContext {
            tenant: None,
            account: None,
            subscription: None,
            project: Some("project-a".into()),
            region: Some("global".into()),
            zone: None,
            request_id: Some("request-a".into()),
            export_id: Some("export-a".into()),
            collector_id: "gcs-export".into(),
            collector_version: "2".into(),
            acquired_at: "2026-12-30T00:00:00Z".into(),
            observed_from: None,
            observed_until: None,
            retention_until: None,
            original_timezone: Some("UTC".into()),
        },
        members: vec![ExternalEvidenceMember {
            ordinal: 0,
            locator: "gs://bucket/audit.jsonl".into(),
            object_version: None,
            generation: Some("17".into()),
            size_bytes: 128,
            sha256: Some("a".repeat(64)),
            blake3: None,
        }],
        signature: None,
        manifest_blake3: String::new(),
    }
    .seal()
    .unwrap()
}

#[test]
fn external_evidence_manifest_is_stored_with_immutable_context_and_audit_entry() {
    let mut connection = CaseWriteSession::open_in_memory().unwrap();
    connection.run_migrations().unwrap();
    insert_case(&connection, "case", "Case").unwrap();
    let manifest = manifest();
    let summary = connection
        .with_immediate_tx(|tx| ExternalEvidenceRepo::insert(tx, "case", &manifest))
        .unwrap();
    let listed = ExternalEvidenceRepo::list(&connection, "case").unwrap();
    assert!(ExternalEvidenceRepo::list(&connection, "other")
        .unwrap()
        .is_empty());
    assert!(connection
        .with_immediate_tx(|tx| ExternalEvidenceRepo::insert(tx, "case", &manifest))
        .is_err());
    let audit = AuditRepo::new(&connection)
        .query(Some("case"), Some("external_evidence.register"), 10, 0)
        .unwrap();
    assert_eq!(summary.provider, ExternalEvidenceProvider::Gcp);
    assert_eq!(summary.member_count, 1);
    assert_eq!(summary.state, "registered");
    assert_eq!(listed, [summary]);
    assert_eq!(audit.len(), 1);
}
