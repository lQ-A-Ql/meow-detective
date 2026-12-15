#[path = "../../persistence-sqlite/tests/support/session_contract.rs"]
mod contract;

#[test]
fn source_sessions_reject_external_raw_access_and_writable_stores() {
    contract::check(
        env!("CARGO_MANIFEST_DIR"),
        &["persistence_source", "persistence_sqlite"],
    );
}
