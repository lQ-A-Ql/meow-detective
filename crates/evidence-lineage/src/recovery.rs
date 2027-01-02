use std::{path::Path, sync::atomic::AtomicBool};

use domain::structure::StructureResourcePolicy;
use persistence_source::analysis_results::ReadOnlySourcePageStorage;
use persistence_sqlite::repositories::ProjectionClaim;
use persistence_sqlite::repositories::SnapshotProjectionEvidence;
use persistence_sqlite::repositories::StoredStructureReceipt;
use persistence_sqlite::repositories::StructureReceiptRepo;
use source_kernel::resources::current_pool;
use source_kernel::resources::ResourcePermit;
use source_kernel::resources::Resources;

use super::{
    manifest::{self, LineageCheckpoint},
    page_storage,
    page_writer::SealedPages,
    pages::LineagePageCursor,
    LineageManifest, LineagePublicationError, LineagePublicationResult,
};

pub struct RecoveredLineage {
    pub(super) archive: Option<super::projection::ArchiveBuild>,
    pub(super) archive_finalization: Option<super::projection::ArchiveFinalization>,
    pub(super) archive_page: Option<super::projection::ArchivePage>,
    pub(super) archive_retries: u32,
    pub(super) prefetch: Option<super::page_prefetch::PagePrefetch>,
    pub(super) pages: SealedPages,
    pub(super) snapshot: Option<SnapshotProjectionEvidence>,
    pub(super) next: Option<LineagePageCursor>,
    pub(super) completed_pages: u64,
    pub(super) scheduler_batch_pages: Option<u32>,
    pub(super) claim: Option<ProjectionClaim>,
    pub(super) investigation: bool,
}

pub fn recover(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    checkpoint: &LineageCheckpoint,
    policy: &StructureResourcePolicy,
    cancel: &AtomicBool,
) -> LineagePublicationResult<RecoveredLineage> {
    if connection.in_transaction() {
        return Err(LineagePublicationError::Binding);
    }
    let resolved =
        super::recovery_manifest::load(connection, &checkpoint.case_id, &checkpoint.intent_id)?;
    if resolved.checkpoint != *checkpoint {
        return Err(LineagePublicationError::Binding);
    }
    recover_resolved(connection, root, resolved, policy, cancel)
}

pub(super) fn recover_resolved(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    resolved: super::recovery_manifest::ResolvedManifest,
    policy: &StructureResourcePolicy,
    cancel: &AtomicBool,
) -> LineagePublicationResult<RecoveredLineage> {
    let super::recovery_manifest::ResolvedManifest {
        checkpoint,
        manifest,
        identity,
        intent: previous,
    } = resolved;
    let intent = persistence_sqlite::repositories::EvidenceLineageRepo::new(connection)
        .projection_intent(&checkpoint.case_id, &checkpoint.intent_id)?
        .ok_or(LineagePublicationError::Binding)?;
    if intent.assertion_version_id != previous.assertion_version_id
        || intent.projection != previous.projection
        || intent.manifest_sha256 != previous.manifest_sha256
        || intent.progress.completed_items > manifest.page_count
        || (intent.progress.completed_items == 0 && intent.progress.cursor.is_some())
    {
        return Err(LineagePublicationError::Binding);
    }
    let investigation = intent.projection == manifest::INVESTIGATION;
    manifest.require_policy(policy)?;
    let (native, binding_digest, permit) = open_verified_page_storage(
        connection,
        root,
        &manifest,
        &checkpoint.manifest_blake3,
        policy,
        cancel,
    )?;
    let mut evidence = super::origin::restore(root, &manifest)?;

    let next = verify_pages(
        &native,
        &manifest,
        &binding_digest,
        intent.progress.completed_items,
        evidence.as_mut(),
        cancel,
        policy,
    )?;
    let expected_cursor = next.as_ref().map(serde_json::to_string).transpose()?;
    if intent.progress.completed_items != 0 && intent.progress.cursor != expected_cursor {
        return Err(LineagePublicationError::Binding);
    }
    let snapshot = if investigation {
        if let Some(evidence) = evidence {
            let _verified =
                evidence.seal_lineage_projection(binding_digest.clone(), next.clone())?;
        }
        None
    } else {
        evidence
            .map(|evidence| evidence.seal_lineage_projection(binding_digest.clone(), next.clone()))
            .transpose()?
    };
    Ok(RecoveredLineage {
        archive: None,
        archive_finalization: None,
        archive_page: None,
        archive_retries: 0,
        pages: SealedPages {
            identity,
            native,
            manifest,
            binding_blake3: binding_digest,
            _permit: permit,
        },
        snapshot,
        next,
        completed_pages: intent.progress.completed_items,
        claim: None,
        investigation,

        prefetch: None,
        scheduler_batch_pages: None,
    })
}

fn open_verified_page_storage(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    manifest: &LineageManifest,
    manifest_blake3: &str,
    policy: &StructureResourcePolicy,
    cancel: &AtomicBool,
) -> LineagePublicationResult<(ReadOnlySourcePageStorage, String, ResourcePermit)> {
    let original = StructureReceiptRepo::new(connection)
        .get_for_run(&manifest.binding.owner, manifest.binding.receipt.id())?
        .ok_or(LineagePublicationError::Binding)?;
    let reference = match original {
        StoredStructureReceipt::Range(ref receipt) => {
            domain::evidence_lineage::ReceiptRef::from_verification(receipt)?
        }
        StoredStructureReceipt::Snapshot(ref receipt) => {
            domain::evidence_lineage::ReceiptRef::from_snapshot(receipt)?
        }
    };
    if reference != manifest.binding.receipt {
        return Err(LineagePublicationError::Binding);
    }
    let permit = reserve(policy, cancel)?;
    let scope = manifest.origin.scope();
    let attempt = match &original {
        StoredStructureReceipt::Range(receipt) => &receipt.attempt,
        StoredStructureReceipt::Snapshot(receipt) => &receipt.attempt,
    };
    let native = ReadOnlySourcePageStorage::open(
        root,
        reference.generation().source_revision(),
        scope,
        attempt,
    )?;
    if let StoredStructureReceipt::Range(receipt) = &original {
        native.require_range_inputs(receipt)?;
    }
    let binding_digest = page_storage::binding_digest(&manifest.binding)?;
    page_storage::read_manifest(native.store()?, manifest, &binding_digest, manifest_blake3)?;
    Ok((native, binding_digest, permit))
}

fn reserve(
    policy: &StructureResourcePolicy,
    cancel: &AtomicBool,
) -> LineagePublicationResult<ResourcePermit> {
    Ok(current_pool().try_acquire(
        Resources {
            bytes: policy
                .page_bytes
                .checked_mul(2)
                .ok_or(LineagePublicationError::Binding)?,
            ..Default::default()
        },
        Some(cancel),
    )?)
}

fn verify_pages(
    native: &ReadOnlySourcePageStorage,
    manifest: &LineageManifest,
    binding_digest: &str,
    completed_pages: u64,
    mut evidence: Option<&mut persistence_sqlite::repositories::SnapshotExecutionEvidence>,
    cancel: &AtomicBool,
    policy: &StructureResourcePolicy,
) -> LineagePublicationResult<Option<LineagePageCursor>> {
    let mut prior = None;
    let mut next = None;
    let mut facts = 0u64;
    for index in 0..manifest.page_count {
        evidence_core::reader::check_read_control(cancel, policy.deadline_unix_ms)?;
        let (cursor, verified) =
            page_storage::read_index(native.store()?, manifest, binding_digest, index, cancel)?;
        let page = verified.page();
        if page.previous != prior {
            return Err(LineagePublicationError::Binding);
        }
        if let Some(evidence) = evidence.as_deref_mut() {
            evidence.begin_membership_page();
            for fact in &page.facts {
                evidence.lineage_record(fact)?;
            }
        }
        facts = facts
            .checked_add(page.facts.len() as u64)
            .ok_or(LineagePublicationError::Binding)?;
        if index.checked_add(completed_pages + 1) == Some(manifest.page_count) {
            next = Some(cursor.clone());
        }
        prior = Some(cursor);
    }
    if prior != manifest.last_page || facts != manifest.fact_count {
        return Err(LineagePublicationError::Binding);
    }
    Ok(next)
}
