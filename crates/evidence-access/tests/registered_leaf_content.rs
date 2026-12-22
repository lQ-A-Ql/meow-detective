#[path = "support/registered_leaf_concurrency.rs"]
mod concurrency;
#[path = "support/isolated_process.rs"]
mod isolated_process;
#[allow(dead_code)]
#[path = "support/registered_verification.rs"]
mod support;
use evidence_access as evidence;

use std::{
    io::{Read, Seek, SeekFrom},
    sync::atomic::AtomicBool,
};

use domain::structure::StructureAttemptRef;
use evidence_access::structure_access::{
    open_verified_view, plan_registered_access, verify_registered_access, RegisteredAccessRequest,
};
use sha2::{Digest, Sha256};
use source_kernel::source_runtime::global_leaf_admission;
use source_kernel::source_runtime::global_leaf_cache;
use source_kernel::source_runtime::VerificationBatch;
use support::registered_source::bytes;
use support::{demand, Fixture};

fn request(
    source: &domain::structure::SourceRevisionRef,
    size: u64,
    consumer: &str,
    attempt: StructureAttemptRef,
) -> RegisteredAccessRequest {
    RegisteredAccessRequest {
        demand: demand(source, size, &[(0, 4096)], consumer)
            .with_attempt(attempt)
            .unwrap(),
        file_id: None,
    }
}

#[test]
fn overlapping_registered_raw_receipts_share_one_complete_verified_unit() {
    if isolated_process::run_in_child(
        "overlapping_registered_raw_receipts_share_one_complete_verified_unit",
        &[],
    ) {
        return;
    }
    let fixture = Fixture::new();
    let content = bytes();
    let source = fixture.source("shared-leaf-content", &content, &[]);
    let digest = hex::encode(Sha256::digest(&content[..4096]));
    let before = global_leaf_cache().snapshot().unwrap();
    let admission_before = global_leaf_admission().snapshot().completed_service_bytes;
    let attempts = [
        StructureAttemptRef {
            attempt_id: "leaf-consumer-a".into(),
            owner: "leaf-owner".into(),
        },
        StructureAttemptRef {
            attempt_id: "leaf-consumer-b".into(),
            owner: "leaf-owner".into(),
        },
    ];
    let receipts = attempts
        .iter()
        .enumerate()
        .map(|(index, attempt)| {
            let batch = VerificationBatch::new(Some(attempt.clone())).unwrap();
            verify_registered_access(
                &fixture.conn,
                fixture.root.path(),
                request(
                    &source,
                    content.len() as u64,
                    &format!("consumer-{index}"),
                    attempt.clone(),
                ),
                &batch,
                "registered-source/1",
                Some(&digest),
                false,
                &AtomicBool::new(false),
            )
            .unwrap()
        })
        .collect::<Vec<_>>();
    let after = global_leaf_cache().snapshot().unwrap();
    let admission_after = global_leaf_admission().snapshot().completed_service_bytes;
    assert_eq!(after.loader_calls - before.loader_calls, 1);
    assert_eq!(
        admission_after - admission_before,
        u128::try_from(content.len()).unwrap()
    );
    assert!(after.cache_hits > before.cache_hits);
    assert_ne!(receipts[0].receipt().id, receipts[1].receipt().id);
    assert_eq!(receipts[0].receipt().output_sha256, digest);
    assert_eq!(receipts[1].receipt().output_sha256, digest);
    assert_eq!(receipts[0].receipt().attempt, attempts[0]);
    assert_eq!(receipts[1].receipt().attempt, attempts[1]);
}

#[test]
fn fresh_registered_raw_reads_bypass_the_verified_unit_cache() {
    if isolated_process::run_in_child(
        "fresh_registered_raw_reads_bypass_the_verified_unit_cache",
        &[],
    ) {
        return;
    }
    let fixture = Fixture::new();
    let content = bytes();
    let source = fixture.source("fresh-leaf-content", &content, &[]);
    let before = global_leaf_cache().snapshot().unwrap();
    let admission_before = global_leaf_admission().snapshot().completed_service_bytes;
    let cancel = AtomicBool::new(false);
    let open = || {
        open_verified_view(
            plan_registered_access(
                &fixture.conn,
                fixture.root.path(),
                request(
                    &source,
                    content.len() as u64,
                    "fresh-consumer",
                    StructureAttemptRef {
                        attempt_id: "fresh-attempt".into(),
                        owner: "fresh-owner".into(),
                    },
                ),
                &cancel,
            )
            .unwrap(),
            &cancel,
        )
        .unwrap()
    };
    let mut first = open();
    let mut output = [0; 4096];
    first.read_exact(&mut output).unwrap();
    assert_eq!(output, content[..4096]);
    let mut fresh = open();
    fresh.configure_fresh_read();
    fresh.seek(SeekFrom::Start(0)).unwrap();
    fresh.read_exact(&mut output).unwrap();
    assert_eq!(output, content[..4096]);
    let mut after_fresh = open();
    after_fresh.read_exact(&mut output).unwrap();
    let after = global_leaf_cache().snapshot().unwrap();
    let admission_after = global_leaf_admission().snapshot().completed_service_bytes;
    assert_eq!(after.loader_calls - before.loader_calls, 3);
    assert_eq!(
        admission_after - admission_before,
        u128::try_from(content.len() * 3).unwrap()
    );
}

#[test]
fn fresh_registered_raw_rejects_a_replacement_against_the_expected_range_digest() {
    use std::io::Write;

    let fixture = Fixture::new();
    let content = bytes();
    let source = fixture.source("corrupt-leaf-content", &content, &[]);
    let path = fixture.path("corrupt-leaf-content");
    let modified = path.metadata().unwrap().modified().unwrap();
    let mut file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.write_all(&vec![0x7f; 4096]).unwrap();
    file.sync_all().unwrap();
    file.set_times(std::fs::FileTimes::new().set_modified(modified))
        .unwrap();
    drop(file);
    let cancel = AtomicBool::new(false);
    let attempt = StructureAttemptRef {
        attempt_id: "corrupt-attempt".into(),
        owner: "corrupt-owner".into(),
    };
    let batch = VerificationBatch::new(Some(attempt.clone())).unwrap();
    let error = verify_registered_access(
        &fixture.conn,
        fixture.root.path(),
        request(&source, content.len() as u64, "corrupt-consumer", attempt),
        &batch,
        "registered-source/1",
        Some(&hex::encode(Sha256::digest(&content[..4096]))),
        true,
        &cancel,
    )
    .unwrap_err();
    assert!(
        matches!(error, evidence_access::structure_access::TargetAccessError::Io(error)
        if error.kind() == std::io::ErrorKind::InvalidData)
    );
}

#[test]
fn concurrent_overlapping_receipts_share_one_running_load_and_cancel_only_one_consumer() {
    let test =
        "concurrent_overlapping_receipts_share_one_running_load_and_cancel_only_one_consumer";
    if isolated_process::run_in_child(test, &[]) {
        return;
    }
    for cancel_first in [false, true] {
        let fixture = Fixture::new();
        let content = bytes();
        let source = fixture.source("concurrent-leaf", &content, &[]);
        let before = global_leaf_cache().snapshot().unwrap();
        let admission_before = global_leaf_admission().snapshot();
        let pool = source_kernel::resources::global_pool();
        let held = pool
            .try_acquire(
                source_kernel::resources::Resources {
                    cpu: pool.limits().cpu,
                    ..Default::default()
                },
                None,
            )
            .unwrap();
        let root = fixture.root.path();
        let source = &source;
        let cancel = AtomicBool::new(false);
        let retained = std::thread::scope(|threads| {
            let first =
                threads.spawn(|| concurrency::verify(root, source, 0, &cancel, &content[..4096]));
            let started = std::time::Instant::now();
            while global_leaf_cache().snapshot().unwrap().loading == 0 {
                assert!(started.elapsed() < std::time::Duration::from_secs(10));
                std::thread::yield_now();
            }
            let second = threads.spawn(|| {
                concurrency::verify(
                    root,
                    source,
                    2048,
                    &AtomicBool::new(false),
                    &content[2048..6144],
                )
            });
            concurrency::wait_for_shared_load();
            if cancel_first {
                cancel.store(true, std::sync::atomic::Ordering::Release);
            }
            drop(held);
            let first = first.join().unwrap();
            let second = second.join().unwrap().unwrap();
            if cancel_first {
                assert!(first.is_err());
            } else {
                let first = first.unwrap();
                assert_ne!(first.receipt().id, second.receipt().id);
                assert_eq!(
                    first.receipt().output_sha256,
                    hex::encode(Sha256::digest(&content[..4096]))
                );
            }
            second
        });
        assert_eq!(
            retained.receipt().output_sha256,
            hex::encode(Sha256::digest(&content[2048..6144]))
        );
        let after = global_leaf_cache().snapshot().unwrap();
        assert_eq!(after.loader_calls - before.loader_calls, 1);
        assert_eq!(after.shared_waits - before.shared_waits, 1);
        assert_eq!(after.loading, 0);
        assert_eq!(after.waiting, 0);
        assert_eq!(
            global_leaf_admission().snapshot().completed_service_bytes
                - admission_before.completed_service_bytes,
            content.len() as u128
        );
        global_leaf_cache()
            .clear_key(&fixture.case_id.0, None)
            .unwrap();
    }
}
