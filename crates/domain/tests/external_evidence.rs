use domain::external_evidence::{
    ExternalAcquisitionContext, ExternalEvidenceError, ExternalEvidenceKind,
    ExternalEvidenceManifest, ExternalEvidenceMember, ExternalEvidenceMode,
    ExternalEvidenceProvider,
};

fn make_manifest() -> ExternalEvidenceManifest {
    ExternalEvidenceManifest {
        schema_version: 1,
        set_id: "set-1".into(),
        provider: ExternalEvidenceProvider::Aws,
        kind: ExternalEvidenceKind::CloudTrail,
        mode: ExternalEvidenceMode::OfflineExport,
        context: ExternalAcquisitionContext {
            tenant: Some("tenant".into()),
            account: Some("123456789012".into()),
            subscription: None,
            project: None,
            region: Some("us-east-1".into()),
            zone: None,
            request_id: Some("request-1".into()),
            export_id: Some("export-1".into()),
            collector_id: "s3-export".into(),
            collector_version: "1".into(),
            acquired_at: "2026-12-30T00:00:00Z".into(),
            observed_from: Some("2026-12-29T00:00:00Z".into()),
            observed_until: Some("2026-12-30T00:00:00Z".into()),
            retention_until: None,
            original_timezone: Some("UTC".into()),
        },
        members: vec![ExternalEvidenceMember {
            ordinal: 0,
            locator: "s3://bucket/AWSLogs/account/CloudTrail.json.gz".into(),
            object_version: Some("version-1".into()),
            generation: None,
            size_bytes: 42,
            sha256: Some("a".repeat(64)),
            blake3: Some("b".repeat(64)),
        }],
        signature: None,
        manifest_blake3: String::new(),
    }
}

#[test]
fn sealed_manifest_is_content_addressed_and_preserves_provider_context() {
    let mut manifest = make_manifest().seal().unwrap().validate().unwrap();
    assert_eq!(manifest.registration_state(), "registered");
    assert_eq!(manifest.provider, ExternalEvidenceProvider::Aws);
    assert_eq!(
        manifest.members[0].object_version.as_deref(),
        Some("version-1")
    );
    assert_ne!(manifest.manifest_blake3, "b".repeat(64));
    manifest.members[0].object_version = None;
    assert_eq!(manifest.registration_state(), "partial");
    assert_eq!(
        manifest.validate(),
        Err(ExternalEvidenceError::DigestMismatch)
    );
}

#[test]
fn online_connector_and_host_path_are_rejected() {
    let mut manifest = make_manifest();
    manifest.mode = ExternalEvidenceMode::OnlineConnector;
    assert_eq!(
        manifest.seal().unwrap_err(),
        ExternalEvidenceError::OnlineConnectorUnsupported
    );
    let mut invalid_manifest = make_manifest();
    invalid_manifest.members[0].locator = r"C:\evidence\cloudtrail.json".into();
    assert_eq!(
        invalid_manifest.seal().unwrap_err(),
        ExternalEvidenceError::InvalidField("locator")
    );
}
