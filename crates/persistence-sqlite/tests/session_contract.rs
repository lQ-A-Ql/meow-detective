#[path = "support/session_contract.rs"]
mod contract;

#[test]
fn case_sessions_reject_external_raw_access_and_write_promotion() {
    contract::check(
        env!("CARGO_MANIFEST_DIR"),
        &["persistence_sqlite", "domain"],
    );
}
