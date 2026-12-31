use domain::external_evidence::{
    ExternalAcquisitionContext, ExternalEvidenceError, ExternalEvidenceKind,
    ExternalEvidenceManifest, ExternalEvidenceMember, ExternalEvidenceMode,
    ExternalEvidenceProvider, ExternalEvidenceSignature,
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
fn member_and_signature_digests_require_lowercase_hex() {
    for digest in ["A".repeat(64), "b".repeat(63), "g".repeat(64)] {
        let mut manifest = make_manifest();
        manifest.members[0].sha256 = Some(digest.clone());
        assert_eq!(
            manifest.seal().unwrap_err(),
            ExternalEvidenceError::InvalidField("member sha256")
        );
        let mut manifest = make_manifest();
        manifest.members[0].blake3 = Some(digest.clone());
        assert_eq!(
            manifest.seal().unwrap_err(),
            ExternalEvidenceError::InvalidField("member blake3")
        );
        let mut manifest = make_manifest();
        manifest.signature = Some(ExternalEvidenceSignature {
            algorithm: "sha256".into(),
            digest,
        });
        assert_eq!(
            manifest.seal().unwrap_err(),
            ExternalEvidenceError::InvalidField("signature digest")
        );
    }
}

#[test]
fn version_and_generation_are_bounded_nonempty_tokens_when_present() {
    let mut manifest = make_manifest();
    manifest.members[0].object_version = None;
    manifest.members[0].generation = Some("é".repeat(256));
    let sealed = manifest.seal().unwrap();
    assert_eq!(sealed.registration_state(), "registered");
    for invalid in [" ".into(), "a\nb".into(), "é".repeat(257)] {
        let mut version = sealed.clone();
        version.members[0].object_version = Some(invalid.clone());
        assert_eq!(
            version.validate().unwrap_err(),
            ExternalEvidenceError::InvalidField("member object_version")
        );
        let mut generation = make_manifest();
        generation.members[0].generation = Some(invalid);
        assert_eq!(
            generation.seal().unwrap_err(),
            ExternalEvidenceError::InvalidField("member generation")
        );
    }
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
