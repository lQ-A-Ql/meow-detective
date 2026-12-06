use std::{
    path::Path,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

use domain::structure::{SourceRevisionRef, StructureAttemptRef};
use evidence_access::structure_access::{verify_registered_access, RegisteredAccessRequest};
use source_kernel::source_runtime::verification::{ValidatedReceipt, VerificationBatch};

pub fn verify(
    root: &Path,
    source: &SourceRevisionRef,
    start: u64,
    cancel: &AtomicBool,
    expected: &[u8],
) -> Result<std::sync::Arc<ValidatedReceipt>, evidence_access::structure_access::TargetAccessError>
{
    let connection =
        persistence_sqlite::open_existing_case_read_only(&root.join("app.db")).unwrap();
    let attempt = StructureAttemptRef {
        attempt_id: format!("independent-{start}"),
        owner: "stage-c-owner".into(),
    };
    let batch = VerificationBatch::new(Some(attempt.clone())).unwrap();
    let requested = super::support::demand(
        source,
        16384,
        &[(start, 4096)],
        &format!("consumer-{start}"),
    )
    .with_attempt(attempt)
    .unwrap();
    verify_registered_access(
        &connection,
        root,
        RegisteredAccessRequest {
            demand: requested,
            file_id: None,
        },
        &batch,
        "registered-source/1",
        Some(&infrastructure::hashing::sha256_bytes(expected)),
        false,
        cancel,
    )
}

pub fn wait_for_shared_load() {
    let started = Instant::now();
    while source_kernel::source_runtime::leaf_cache::global_leaf_cache()
        .snapshot()
        .unwrap()
        .waiting
        == 0
    {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "second consumer did not subscribe to the active unit"
        );
        std::thread::yield_now();
    }
}
