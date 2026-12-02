use domain::structure::{ByteRangeSet, VerificationReceipt};
use source_kernel::source_runtime::namespace_snapshot::NamespaceSnapshotPage;

use super::{super::RuntimeError, namespace_result::NativeNamespaceResult};

pub(super) fn validate(
    result: &NativeNamespaceResult,
    page: &NamespaceSnapshotPage,
    receipts: &[VerificationReceipt],
) -> Result<(), RuntimeError> {
    let entries = page
        .entries
        .iter()
        .filter(|entry| entry.is_file() && entry.size != Some(0))
        .collect::<Vec<_>>();
    if !result.verify_content {
        if !receipts.is_empty() {
            return Err(RuntimeError::InvalidOutput);
        }
        return Ok(());
    }
    if receipts.len() != entries.len() {
        return Err(RuntimeError::InvalidOutput);
    }
    for (entry, receipt) in entries.into_iter().zip(receipts) {
        receipt
            .validate()
            .map_err(|_| RuntimeError::InvalidOutput)?;
        let size = entry.size.ok_or(RuntimeError::InvalidOutput)?;
        let ranges = match &result.target {
            domain::structure::TargetSelector::File {
                range: Some(range), ..
            } => ByteRangeSet::new(size, vec![*range]),
            _ => ByteRangeSet::full(size),
        }
        .map_err(|_| RuntimeError::InvalidOutput)?;
        if receipt.source_revision != result.capture.source
            || receipt.attempt.attempt_id != result.checkpoint.attempt_id
            || receipt.attempt.owner != result.checkpoint.owner_id
            || receipt.ranges != ranges
            || (receipt.target_fingerprint
                != format!(
                    "{}{}",
                    evidence_access::structure_access::BTRFS_FILE_TARGET_PREFIX,
                    entry.id.0,
                )
                && receipt.target_fingerprint
                    != format!(
                        "{}{}",
                        evidence_access::structure_access::CEPHFS_FILE_TARGET_PREFIX,
                        entry.id.0,
                    ))
            || (ranges.is_full()
                && entry.hash_sha256.is_some()
                && receipt.expected_sha256 != entry.hash_sha256)
        {
            return Err(RuntimeError::InvalidOutput);
        }
    }
    Ok(())
}
