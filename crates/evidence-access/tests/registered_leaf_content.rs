#[path = "support/isolated_process.rs"]
mod isolated_process;
#[allow(dead_code)]
#[path = "support/registered_verification.rs"]
mod support;

use std::{
    io::{Read, Seek, SeekFrom},
    sync::atomic::AtomicBool,
};

use domain::structure::StructureAttemptRef;
use evidence_access::structure_access::{
    open_verified_view, plan_registered_access, verify_registered_access, RegisteredAccessRequest,
};
use sha2::{Digest, Sha256};
use source_kernel::source_runtime::{
    leaf_admission::global_leaf_admission, leaf_cache::global_leaf_cache,
    verification::VerificationBatch,
};
use support::{bytes, demand, Fixture};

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
fn registered_raw_rejects_stable_but_corrupt_bytes_against_the_content_manifest() {
    use std::io::Write;

    let fixture = Fixture::new();
    let content = bytes();
    let source = fixture.source("corrupt-leaf-content", &content, &[]);
    let path = fixture.path("corrupt-leaf-content");
    let mut file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    file.write_all(&vec![0x7f; 4096]).unwrap();
    file.sync_all().unwrap();
    let cancel = AtomicBool::new(false);
    let plan = plan_registered_access(
        &fixture.conn,
        fixture.root.path(),
        request(
            &source,
            content.len() as u64,
            "corrupt-consumer",
            StructureAttemptRef {
                attempt_id: "corrupt-attempt".into(),
                owner: "corrupt-owner".into(),
            },
        ),
        &cancel,
    )
    .unwrap();
    let mut view = open_verified_view(plan, &cancel).unwrap();
    let error = view.read_exact(&mut [0; 4096]).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
}
