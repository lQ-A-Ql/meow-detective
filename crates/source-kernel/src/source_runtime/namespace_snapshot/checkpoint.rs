use artifact_storage::ObjectAddress;
use domain::structure::SourceRevisionRef;
use persistence_source::{store::SourceGenerationManifest, SourceWriteAccess};
use serde::{Deserialize, Serialize};

use super::{
    cursor::CursorState, FileNamespaceSnapshot, NamespaceSnapshotError, NamespaceSnapshotPage,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NamespaceCheckpoint {
    pub receipt_sha256: String,
    pub cursor: String,
    pub last_page_sha256: String,
    pub next_ordinal: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct PageReceipt {
    version: u32,
    source: SourceRevisionRef,
    manifest: SourceGenerationManifest,
    cursor_binding: String,
    expires_unix_ms: Option<i64>,
    input: CursorState,
    page: NamespaceSnapshotPage,
    next: Option<CursorState>,
}

impl PageReceipt {
    pub(super) fn new(
        owner: &FileNamespaceSnapshot,
        input: CursorState,
        page: NamespaceSnapshotPage,
        next: Option<CursorState>,
    ) -> Self {
        let (binding, expires_unix_ms) = owner.cursors.receipt_binding();
        Self {
            version: 1,
            source: owner.scope.source().clone(),
            manifest: owner.manifest.clone(),
            cursor_binding: binding.into(),
            expires_unix_ms,
            input,
            page,
            next,
        }
    }
}

pub(super) fn persist(
    owner: &FileNamespaceSnapshot,
    writer: &(impl SourceWriteAccess + ?Sized),
    page: &NamespaceSnapshotPage,
) -> Result<NamespaceCheckpoint, NamespaceSnapshotError> {
    let receipt = owner
        .last_page
        .as_ref()
        .ok_or(NamespaceSnapshotError::InvalidCheckpoint)?;
    if receipt.page != *page {
        return Err(NamespaceSnapshotError::InvalidCheckpoint);
    }
    let next = receipt
        .next
        .as_ref()
        .ok_or(NamespaceSnapshotError::CompleteCheckpoint)?;
    let native = checkpoint_writer(owner, writer)?;
    let object = native
        .artifacts()
        .put_bytes(&serde_json::to_vec(receipt)?)?;
    Ok(NamespaceCheckpoint {
        receipt_sha256: object.address.as_str().into(),
        cursor: page
            .next_cursor
            .clone()
            .ok_or(NamespaceSnapshotError::InvalidCheckpoint)?,
        last_page_sha256: page.page_sha256.clone(),
        next_ordinal: next.ordinal,
    })
}

fn checkpoint_writer(
    owner: &FileNamespaceSnapshot,
    writer: &(impl SourceWriteAccess + ?Sized),
) -> Result<persistence_source::runtime::ReadWriteSourceStorageHandle, NamespaceSnapshotError> {
    let source = owner.scope.source();
    if persistence_source::control::identity::source_id(writer)?.as_deref()
        != Some(source.source_id.as_str())
    {
        return Err(NamespaceSnapshotError::SourceInvalidated);
    }
    let root = writer
        .case_root()?
        .ok_or(NamespaceSnapshotError::Unavailable)?;
    let actual_root = std::fs::canonicalize(root).map_err(NamespaceSnapshotError::CheckpointIo)?;
    let expected_root = std::fs::canonicalize(owner.native.artifacts().case_root())
        .map_err(NamespaceSnapshotError::CheckpointIo)?;
    if actual_root != expected_root {
        return Err(NamespaceSnapshotError::SourceInvalidated);
    }
    let source_id = domain::DataSourceId(source.source_id.clone());
    let current = persistence_source::runtime::open_source_for_read(writer)?;
    let generation = crate::source_runtime::read_scope::catalog_generation(source, &current)
        .map_err(NamespaceSnapshotError::Scope)?;
    crate::source_runtime::read_scope::require_generation(&owner.scope, &generation)
        .map_err(|_| NamespaceSnapshotError::SourceInvalidated)?;
    Ok(persistence_source::runtime::open_source_for_build(
        writer, &source_id,
    )?)
}

pub(super) fn restore(
    owner: &mut FileNamespaceSnapshot,
    checkpoint: &NamespaceCheckpoint,
) -> Result<(), NamespaceSnapshotError> {
    let address = ObjectAddress::parse(&checkpoint.receipt_sha256)?;
    let objects = owner.native.artifacts();
    let metadata = std::fs::symlink_metadata(objects.object_path(&address))
        .map_err(NamespaceSnapshotError::CheckpointIo)?;
    if !metadata.is_file()
        || metadata.file_type().is_symlink()
        || metadata.len() > owner.page_bytes * 3 + 64 * 1024
    {
        return Err(NamespaceSnapshotError::InvalidCheckpoint);
    }
    let receipt: PageReceipt = serde_json::from_slice(&objects.read(&address)?)?;
    validate(owner, checkpoint, &receipt)?;
    let next = receipt
        .next
        .as_ref()
        .ok_or(NamespaceSnapshotError::CompleteCheckpoint)?
        .clone();
    owner.cursors.resume(
        receipt.cursor_binding.clone(),
        receipt.expires_unix_ms,
        next,
    )?;
    verify_prefix(owner, &receipt)
}

fn verify_prefix(
    owner: &FileNamespaceSnapshot,
    receipt: &PageReceipt,
) -> Result<(), NamespaceSnapshotError> {
    let mut input = CursorState::default();
    loop {
        owner.validate()?;
        let replay = super::paging::collect(owner, &input)?;
        if input.ordinal == receipt.input.ordinal {
            if input != receipt.input || replay.page != receipt.page || replay.next != receipt.next
            {
                return Err(NamespaceSnapshotError::InvalidCheckpoint);
            }
            return Ok(());
        }
        input = replay
            .next
            .filter(|next| next.ordinal > input.ordinal && next.ordinal <= receipt.input.ordinal)
            .ok_or(NamespaceSnapshotError::InvalidCheckpoint)?;
    }
}

fn validate(
    owner: &FileNamespaceSnapshot,
    checkpoint: &NamespaceCheckpoint,
    receipt: &PageReceipt,
) -> Result<(), NamespaceSnapshotError> {
    let next = receipt
        .next
        .as_ref()
        .ok_or(NamespaceSnapshotError::CompleteCheckpoint)?;
    let ordinal = receipt
        .input
        .ordinal
        .checked_add(receipt.page.entries.len() as u64)
        .ok_or(NamespaceSnapshotError::Overflow)?;
    if receipt.version != 1
        || receipt.source != *owner.scope.source()
        || receipt.manifest != owner.manifest
        || receipt.page.snapshot_id != owner.snapshot_id
        || receipt.page.query_sha256 != owner.query_sha256
        || receipt.page.first_ordinal != receipt.input.ordinal
        || receipt.page.entries.is_empty()
        || receipt.page.entries.len() > owner.page_rows
        || receipt.page.eof_witness.is_some()
        || next.ordinal != ordinal
        || next.previous_page_sha256 != receipt.page.page_sha256
        || checkpoint.next_ordinal != ordinal
        || checkpoint.last_page_sha256 != receipt.page.page_sha256
        || receipt.page.next_cursor.as_deref() != Some(checkpoint.cursor.as_str())
        || super::paging::page_digest(owner, &receipt.input, &receipt.page.entries, false)?
            != receipt.page.page_sha256
    {
        return Err(NamespaceSnapshotError::InvalidCheckpoint);
    }
    Ok(())
}
