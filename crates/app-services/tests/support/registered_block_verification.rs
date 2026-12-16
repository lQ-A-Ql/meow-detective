use std::{path::Path, sync::atomic::AtomicBool};

use domain::structure::{
    ByteRange, ByteRangeSet, ReadDemand, ReadIntent, ReadPriority, ReadVerification,
    SourceRevisionRef, StructureAttemptRef, VerificationReceipt,
};
use evidence_access::structure_access::{verify_registered_access, RegisteredAccessRequest};
use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;
use source_kernel::source_runtime::verification::{VerificationBatch, VerificationBatchStats};

pub fn verify_range(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    source: &SourceRevisionRef,
    range: ByteRange,
    deep: bool,
    attempt: StructureAttemptRef,
) -> (VerificationReceipt, VerificationBatchStats) {
    let (_, content) = SourceRevisionRepo::new(connection)
        .current(&source.case_id, &source.source_id)
        .unwrap();
    let ranges = ByteRangeSet::new(content.logical_size, [range]).unwrap();
    let expected = ranges
        .is_full()
        .then_some(content.logical_sha256.as_deref())
        .flatten();
    let batch = if deep {
        VerificationBatch::new_deep(Some(attempt.clone())).unwrap()
    } else {
        VerificationBatch::new(Some(attempt.clone())).unwrap()
    };
    let request = RegisteredAccessRequest {
        demand: ReadDemand::new(
            source.clone(),
            format!("source-revision:{}:{}", source.source_id, source.revision),
            ReadIntent::ContentRead,
            ranges,
            ReadPriority::Interactive,
            None,
            true,
            vec!["native-range-acceptance".into()],
            ReadVerification::ContentDigest,
        )
        .unwrap()
        .with_attempt(attempt.clone())
        .unwrap(),
        file_id: None,
    };
    let proof = verify_registered_access(
        connection,
        root,
        request,
        &batch,
        "registered-native-range/1",
        expected,
        false,
        &AtomicBool::new(false),
    )
    .unwrap();
    proof.validate().unwrap();
    let receipt = proof.receipt().clone();
    assert_eq!(receipt.attempt, attempt);
    assert_eq!(receipt.bytes_verified, range.length());
    assert_eq!(receipt.bytes_verified, receipt.ranges.covered_bytes());
    assert_eq!(receipt.output_sha256.len(), 64);
    (receipt, batch.stats().unwrap())
}
