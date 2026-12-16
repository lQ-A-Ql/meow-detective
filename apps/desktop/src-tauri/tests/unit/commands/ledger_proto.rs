use domain::{verify_merkle_proof, MerkleProof, MerkleProofStep};
use persistence_sqlite::repositories::AuditAction;
use persistence_sqlite::repositories::AuditRepo;
use prost::Message;
use tauri::ipc::InvokeBody;
use transport::proto::meow::ledger::v1 as wire;

#[test]
fn ledger_binary_adapter_preserves_real_chain_and_merkle_proof() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.codex-tmp/ledger-proto-tests");
    std::fs::create_dir_all(&root).unwrap();
    let directory = tempfile::tempdir_in(root).unwrap();
    let database = directory.path().join("app.db");
    let mut connection = persistence_sqlite::CaseWriteSession::open_or_create(&database).unwrap();
    connection.run_migrations().unwrap();
    let audit = AuditRepo::new(&connection);
    for action in [AuditAction::CaseCreate, AuditAction::CaseOpen] {
        audit
            .log_simple(Some("case-1"), &action, Some("case-1"))
            .unwrap();
    }
    let service = app_services::ledger_service::LedgerService::default();
    let snapshot = service
        .snapshot(&database, "case-1", "session", Default::default())
        .map_err(transport::CommandError::from_typed_service_error);
    let response =
        wire::SnapshotResponse::decode(super::snapshot_response(snapshot).as_slice()).unwrap();
    let Some(wire::snapshot_response::Result::Value(snapshot)) = response.result else {
        panic!("the actual ledger must return a snapshot");
    };
    assert_eq!(snapshot.entries.len(), 2);
    assert_eq!(snapshot.case_id, "case-1");
    assert_eq!(snapshot.head_sequence, 2);
    assert!(!snapshot.snapshot_id.is_empty());
    assert_eq!(snapshot.verification.unwrap().entry_count, 2);
    let original_entry_hash = snapshot
        .entries
        .iter()
        .find(|entry| entry.sequence == 2)
        .unwrap()
        .entry_hash
        .clone();
    let sealed = app_services::ledger_service::seal_next_batch(&mut connection, "case-1")
        .map_err(transport::CommandError::from_typed_service_error);
    let response = wire::SealResponse::decode(super::seal_response(sealed).as_slice()).unwrap();
    let Some(wire::seal_response::Result::Value(sealed)) = response.result else {
        panic!("sealing the chain must return its batch");
    };
    let batch = sealed.value.unwrap();
    let proof = app_services::ledger_service::get_proof(&connection, "case-1", &batch.id, 2)
        .map_err(transport::CommandError::from_typed_service_error);
    let response = wire::ProofResponse::decode(super::proof_response(proof).as_slice()).unwrap();
    let Some(wire::proof_response::Result::Value(proof)) = response.result else {
        panic!("the stored batch must return its proof");
    };
    assert_eq!(proof.entry_hash, original_entry_hash);
    assert_eq!(proof.merkle_root, batch.merkle_root);
    let merkle_proof = MerkleProof {
        leaf_hash: proof.entry_hash,
        leaf_index: proof.leaf_index,
        leaf_count: proof.leaf_count,
        steps: proof
            .steps
            .into_iter()
            .map(|step| MerkleProofStep {
                sibling_hash: step.sibling_hash,
                sibling_on_left: step.sibling_on_left,
            })
            .collect(),
    };
    assert!(verify_merkle_proof(&merkle_proof, &proof.merkle_root));
    let empty = app_services::ledger_service::seal_next_batch(&mut connection, "case-1")
        .map_err(transport::CommandError::from_typed_service_error);
    let response = wire::SealResponse::decode(super::seal_response(empty).as_slice()).unwrap();
    assert!(matches!(
        response.result,
        Some(wire::seal_response::Result::Value(wire::SealedBatch {
            value: None
        }))
    ));
}

#[test]
fn ledger_requests_preserve_full_sequence_and_protocol_errors() {
    let input = wire::ProofRequest {
        case_id: "case-1".into(),
        batch_id: "batch".into(),
        sequence: u64::MAX,
    };
    let decoded = crate::commands::protobuf::decode_body::<wire::ProofRequest>(&InvokeBody::Raw(
        input.encode_to_vec(),
    ))
    .unwrap();
    assert_eq!(decoded.sequence, u64::MAX);
    let page = wire::SnapshotRequest {
        case_id: "case-1".into(),
        limit: Some(1),
        cursor: Some("cursor".into()),
    };
    let decoded = crate::commands::protobuf::decode_body::<wire::SnapshotRequest>(
        &InvokeBody::Raw(page.encode_to_vec()),
    )
    .unwrap();
    assert_eq!(decoded.case_id, "case-1");
    assert_eq!(decoded.cursor.as_deref(), Some("cursor"));
    let error = crate::commands::protobuf::decode_body::<wire::SealRequest>(&InvokeBody::Json(
        serde_json::json!({}),
    ))
    .unwrap_err();
    let response = wire::SealResponse::decode(super::seal_response(Err(error)).as_slice()).unwrap();
    let Some(wire::seal_response::Result::Error(error)) = response.result else {
        panic!("a nonbinary request must return a protocol error");
    };
    assert_eq!(error.code, "INVALID_INPUT");
}
