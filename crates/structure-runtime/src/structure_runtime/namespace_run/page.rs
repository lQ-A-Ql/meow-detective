use std::{collections::BTreeSet, path::Path, sync::atomic::AtomicBool};

use domain::structure::VerificationReceipt;
use persistence_sqlite::repositories::{
    source_revision_repo::SourceRevisionRepo,
    structure_namespace_checkpoint_repo::{NamespacePageCommit, StructureNamespaceCheckpointRepo},
};

use source_kernel::source_runtime::{
    namespace_snapshot::NamespaceSnapshotPage, snapshot_analysis::SnapshotAnalysisSession,
};

use super::{NamespaceRun, NamespaceRunError, NamespaceRunMode};
use crate::structure_runtime::namespace_file_verifier::NamespaceFileVerifier;

pub(super) fn advance(
    run: &mut NamespaceRun,
    connection: &mut persistence_sqlite::CaseWriteSession,
    root: &Path,
    cancel: &AtomicBool,
) -> Result<(), NamespaceRunError> {
    source_kernel::source_runtime::range_view::check_active(
        cancel,
        run.request.policy.deadline_unix_ms,
    )?;
    let session = SnapshotAnalysisSession::acquire(
        root,
        &run.request.source,
        run.checkpoint.target_id.clone(),
        BTreeSet::from([run.checkpoint.snapshot_id.clone()]),
        run.request.attempt.clone(),
        "namespace-page-v1".into(),
        "namespace-traversal-v1".into(),
    )?;
    let page = run.namespace.page(run.checkpoint.next_cursor.as_deref())?;
    if page.first_ordinal != run.checkpoint.next_ordinal {
        return Err(NamespaceRunError::InvalidCheckpoint);
    }
    let (receipts, proofs) = verify_files(run, connection, root, &page, cancel)?;
    let resume = if page.next_cursor.is_some() {
        let source_writer = persistence_source::SourceWriteSession::open_registered(
            &*connection,
            root,
            &domain::DataSourceId(run.request.source.source_id.clone()),
        )?;
        Some(run.namespace.checkpoint(&source_writer, &page)?)
    } else {
        None
    };
    let next_ordinal = page
        .first_ordinal
        .checked_add(page.entries.len() as u64)
        .ok_or(NamespaceRunError::InvalidCheckpoint)?;
    let output = serde_json::json!({
        "snapshotId": page.snapshot_id, "querySha256": page.query_sha256,
        "nextOrdinal": next_ordinal, "page": page, "resume": resume, "fileReceipts": receipts,
        "previousReceipt": run.last_output.as_ref().map(|reference| reference.receipt_id.as_str()),
        "previousPageSha256": run.checkpoint.last_page_sha256.as_deref().unwrap_or(
            "0000000000000000000000000000000000000000000000000000000000000000"),
        "inputCursor": run.checkpoint.next_cursor,
    });
    let required = serde_json::to_vec(&output)?.len() as u64;
    if required > run.request.policy.page_bytes {
        return Err(NamespaceRunError::OutputBytes {
            required,
            limit: run.request.policy.page_bytes,
        });
    }
    let proof = session.seal(&output)?;
    let reference = run
        .page_storage(root)?
        .write_result(proof.receipt(), &output)?;
    let commit = NamespacePageCommit {
        first_ordinal: page.first_ordinal,
        object_count: page.entries.len() as u64,
        page_sha256: page.page_sha256,
        next_cursor: page.next_cursor,
        eof: page.eof_witness.is_some(),
        output_receipt: proof.receipt().id.clone(),
    };
    for file in &proofs {
        file.validate()?;
    }
    source_kernel::source_runtime::range_view::check_active(
        cancel,
        run.request.policy.deadline_unix_ms,
    )?;
    let guards = proofs
        .iter()
        .map(|file| file.publication_guard())
        .chain(std::iter::once(proof.publication_guard()))
        .collect();
    let checkpoint =
        source_kernel::source_runtime::lease::SourcePublicationFence::with_case_guards(
            connection,
            guards,
            |connection| {
                connection.with_immediate_tx(|transaction| -> Result<_, NamespaceRunError> {
                    SourceRevisionRepo::new(transaction).require_current(&run.request.source)?;
                    let repository = StructureNamespaceCheckpointRepo::new(transaction);
                    let checkpoint = repository
                        .commit_page(&run.checkpoint, &commit)?
                        .ok_or(NamespaceRunError::LostOwner)?;
                    proof.validate()?;
                    run.namespace.validate_current()?;
                    Ok(checkpoint)
                })
            },
        )?;
    run.checkpoint = checkpoint;
    run.last_output = Some(reference);
    Ok(())
}

type FileProof = std::sync::Arc<source_kernel::source_runtime::verification::ValidatedReceipt>;

fn verify_files(
    run: &NamespaceRun,
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    page: &NamespaceSnapshotPage,
    cancel: &AtomicBool,
) -> Result<(Vec<VerificationReceipt>, Vec<FileProof>), NamespaceRunError> {
    let NamespaceRunMode::VerifyContent { ranges } = &run.request.mode else {
        return Ok((vec![], vec![]));
    };
    let verifier = NamespaceFileVerifier::new(
        connection,
        root,
        run.request.source.clone(),
        run.request.attempt.clone(),
        &run.request.policy,
        cancel,
    )?;
    let mut receipts = Vec::new();
    let mut proofs = Vec::new();
    for entry in &page.entries {
        if !entry.is_file() || entry.size == Some(0) {
            continue;
        }
        let proof = verifier.verify(
            connection,
            root,
            entry,
            ranges.clone(),
            &run.request.policy,
            cancel,
        )?;
        proof.validate()?;
        receipts.push(proof.receipt().clone());
        proofs.push(proof);
    }
    Ok((receipts, proofs))
}
