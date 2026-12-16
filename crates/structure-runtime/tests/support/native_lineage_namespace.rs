use super::structure_runtime;
use std::{path::Path, sync::atomic::AtomicBool};

use domain::evidence_lineage::{EvidenceRef, ReceiptRef};
use domain::structure::{SnapshotAnalysisReceipt, SourceCaptureRef};
use structure_runtime::structure_runtime::native_catalog::NativeNamespaceResult;

pub fn assert_file_sources(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    result: &NativeNamespaceResult,
    receipt: &SnapshotAnalysisReceipt,
    parents: &[SourceCaptureRef],
    cancel: &AtomicBool,
) {
    let generation = ReceiptRef::from_snapshot(receipt)
        .unwrap()
        .generation()
        .clone();
    let mut files = 0;
    let mut pages = result.pages(root, cancel).unwrap();
    while let Some(stored) = pages.next_page().unwrap() {
        for entry in stored
            .page
            .entries
            .into_iter()
            .filter(|entry| entry.is_file())
        {
            let subject = EvidenceRef::file(generation.clone(), entry.id).unwrap();
            let versions = super::lineage_query::assert_automatic_sources(
                connection,
                &subject,
                parents,
                &receipt.id,
            );
            assert!(
                !versions.is_empty(),
                "derived file lineage must retain native versions"
            );
            files += 1;
        }
    }
    pages.finish().unwrap();
    assert!(
        files > 0,
        "the real derived catalog must contain file entries"
    );
}
