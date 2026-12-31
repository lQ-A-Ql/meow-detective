use app_services::analysis::{
    list_external_evidence_sets, register_external_evidence_manifest, ExternalEvidenceServiceError,
};
use domain::external_evidence::ExternalEvidenceManifest;
use domain::{CaseId, ErrorCategory, ServiceErrorCategory};
use persistence_sqlite::{test_fixtures::insert_case, CaseReadAccess, CaseWriteSession};
use prost::Message;
use transport::proto::meow::analysis::v1 as wire;

#[test]
fn manifest_byte_limit_precedes_parsing_and_database_access() {
    let mut db = CaseWriteSession::open_in_memory().unwrap();
    let case = CaseId("case-a".into());
    let mut json = "é".repeat(512 * 1024);
    assert!(matches!(
        register_external_evidence_manifest(&mut db, &case, &json),
        Err(ExternalEvidenceServiceError::InvalidJson)
    ));
    json.push(' ');
    let error = register_external_evidence_manifest(&mut db, &case, &json).unwrap_err();
    assert!(matches!(
        error,
        ExternalEvidenceServiceError::ManifestTooLarge
    ));
    assert_eq!(error.category(), ErrorCategory::Validation);
    assert_eq!(db.total_changes(), 0);
}

#[test]
fn registration_and_list_keep_the_same_case_scoped_manifest_summary() {
    let mut db = CaseWriteSession::open_in_memory().unwrap();
    db.run_migrations().unwrap();
    let case = CaseId("case-a".into());
    insert_case(&db, &case.0, "Case A").unwrap();
    let manifest = serde_json::from_value::<ExternalEvidenceManifest>(serde_json::json!({
        "schemaVersion": 1, "setId": "export", "provider": "azure",
        "kind": "azure_activity", "mode": "offline_export",
        "context": {
            "collectorId": "export", "collectorVersion": "1",
            "acquiredAt": "2026-12-01T00:00:00Z"
        },
        "members": [{"ordinal": 0, "locator": "azure://archive/events", "sizeBytes": 42}],
        "manifestBlake3": ""
    }))
    .unwrap()
    .seal()
    .unwrap();
    let mut input = serde_json::to_value(&manifest).unwrap();
    let registered =
        register_external_evidence_manifest(&mut db, &case, &input.to_string()).unwrap();
    assert_eq!(registered.state, "partial");
    let rows = list_external_evidence_sets(&db, &case).unwrap();
    assert_eq!(rows.as_slice(), std::slice::from_ref(&registered));
    assert!(list_external_evidence_sets(&db, &CaseId("case-b".into()))
        .unwrap()
        .is_empty());
    let bytes = transport::analysis::external_evidence_sets(Ok(rows));
    let page = wire::ListExternalEvidenceResponse::decode(bytes.as_slice()).unwrap();
    let Some(wire::list_external_evidence_response::Result::Value(page)) = page.result else {
        panic!("expected registered set");
    };
    let bytes = transport::analysis::external_evidence(Ok(registered));
    let response = wire::RegisterExternalEvidenceResponse::decode(bytes.as_slice()).unwrap();
    let Some(wire::register_external_evidence_response::Result::Value(summary)) = response.result
    else {
        panic!("expected manifest summary");
    };
    assert_eq!(summary.provider, "azure");
    assert_eq!(summary.kind, "azure_activity");
    assert_eq!(page.items, [summary]);
    input["mode"] = "online_connector".into();
    let error =
        register_external_evidence_manifest(&mut db, &case, &input.to_string()).unwrap_err();
    assert_eq!(error.category(), ErrorCategory::Unsupported);
    let error = register_external_evidence_manifest(&mut db, &case, "{").unwrap_err();
    assert_eq!(error.category(), ErrorCategory::Validation);
}
