use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

use domain::{
    structure::SourceRevisionRef, CaseId, DataSource, DataSourceId, DataSourceKind, FileEntryId,
    NestedEvidenceLineage,
};
use evidence_access::source_runtime::nested_range::NestedRangeFactory;
use evidence_core::EvidenceReaderFactory;
use persistence_source::repositories::file_repo::FileRepo;
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo,
    nested_evidence_repo::{NestedEvidenceRepo, NestedRangeLocator},
    source_revision_repo::SourceRevisionRepo,
};
use persistence_sqlite::{CaseWriteSession, CaseWriteTx};

use super::{NestedEvidenceError, NestedEvidenceMaterialized};

pub fn register_fixed_vhd_range(
    conn: &mut CaseWriteSession,
    case_root: &Path,
    case_id: &CaseId,
    reference: &domain::evidence_lineage::EvidenceRef,
    input_fingerprint: &str,
    cancel: &AtomicBool,
) -> Result<NestedEvidenceMaterialized, NestedEvidenceError> {
    check_cancel(cancel)?;
    let (global, expected_scope) = evidence_access::file_service::resolve_catalog_file_reference(
        conn, case_root, case_id, reference,
    )
    .map_err(std::io::Error::other)?;
    let parent_id = global.data_source_id;
    let file_id = &global.local_id.0;
    let parent = source_kernel::source_db::open_ready_source_read_only_by_id(
        conn, case_root, case_id, &parent_id,
    )
    .map_err(std::io::Error::other)?;
    let entry = FileRepo::new(&parent.connection)
        .find_by_id(&FileEntryId(file_id.into()))?
        .filter(|entry| entry.is_file() && entry.data_source_id == parent_id)
        .ok_or(NestedEvidenceError::UnsupportedFormat)?;
    let length = fixed_vhd_payload_length(entry.size)?;
    let locator = NestedRangeLocator {
        parent_id,
        file_id: entry.id,
        revision: input_fingerprint.into(),
        length,
    };
    let factory = NestedRangeFactory::from_locator(case_root, case_id, &locator);
    let identity = domain::structure::canonical_identity_digest(
        "nested-range",
        &(reference, input_fingerprint),
    )
    .map_err(std::io::Error::other)?;
    let source_id = DataSourceId(format!("nested-range-{}", &identity[..32]));
    let lineage = NestedEvidenceLineage {
        parent_data_source_id: locator.parent_id.clone(),
        nested_file_path: entry.path,
        parent_file_id: Some(locator.file_id.0.clone()),
        derived_data_source_id: Some(source_id.clone()),
        offset: 0,
        length,
        probe_kind: "vhd-fixed-range".into(),
    };
    let repo = NestedEvidenceRepo::new(conn);
    let existing = repo.find_range(&source_id)?;
    if existing
        .as_ref()
        .is_some_and(|existing| existing != &locator)
    {
        return Err(NestedEvidenceError::WrongCase);
    }
    let (mut reader, parent_scope) = factory.open_bound_reader()?;
    if parent_scope.source() != expected_scope.source() {
        return Err(NestedEvidenceError::WrongCase);
    }
    let detected = if existing.is_some() {
        None
    } else {
        Some(super::platform::detect(reader.as_mut())?)
    };
    factory.validate_snapshot()?;
    expected_scope.validate_full()?;
    parent_scope.validate_full()?;
    check_cancel(cancel)?;
    publish_range(
        conn,
        NestedRangePublication {
            source_id: &source_id,
            locator: &locator,
            lineage: &lineage,
            platform: detected.as_ref().map(|detected| detected.platform),
            reference,
        },
        expected_scope,
        &parent_scope,
    )?;
    Ok(NestedEvidenceMaterialized {
        result: domain::evidence_task::NestedMaterialized {
            lineage: super::lineage(lineage, reference.clone()),
            derived_data_source_id: source_id.0,
            import_state: "pending".into(),
            import_job_id: None,
        },
        probe: detected.map(|detected| detected.probe),
    })
}

struct NestedRangePublication<'a> {
    source_id: &'a DataSourceId,
    locator: &'a NestedRangeLocator,
    lineage: &'a NestedEvidenceLineage,
    platform: Option<&'a str>,
    reference: &'a domain::evidence_lineage::EvidenceRef,
}

fn publish_range(
    conn: &mut CaseWriteSession,
    range: NestedRangePublication<'_>,
    expected_scope: source_kernel::source_runtime::read_scope::SourceReadScope,
    parent_scope: &source_kernel::source_runtime::read_scope::SourceReadScope,
) -> Result<(), NestedEvidenceError> {
    source_kernel::source_runtime::lease::SourcePublicationFence::with_case_guards(
        conn,
        vec![expected_scope.into(), parent_scope.clone().into()],
        |session| {
            session.with_deferred_tx(|transaction| {
                if let Some(platform) = range.platform {
                    persist_range(
                        transaction,
                        range.source_id,
                        range.locator,
                        range.lineage,
                        platform,
                        parent_scope.source(),
                    )?;
                } else {
                    bind_nested_parent(transaction, range.source_id, parent_scope.source())?;
                }
                NestedEvidenceRepo::new(transaction)
                    .bind_parent_reference(range.source_id, range.reference)?;
                parent_scope.validate_full()?;
                Ok(())
            })
        },
    )
}

fn fixed_vhd_payload_length(file_length: Option<u64>) -> Result<u64, NestedEvidenceError> {
    file_length
        .and_then(|size| size.checked_sub(512))
        .filter(|length| *length > 0 && *length <= 512 * 1024 * 1024 * 1024 && *length % 512 == 0)
        .ok_or(NestedEvidenceError::UnsupportedFormat)
}

fn persist_range(
    conn: &CaseWriteTx<'_>,
    id: &DataSourceId,
    locator: &NestedRangeLocator,
    lineage: &NestedEvidenceLineage,
    platform: &str,
    parent: &SourceRevisionRef,
) -> Result<(), NestedEvidenceError> {
    let mut provenance = domain::DataSourceProvenance::unknown();
    provenance.evidence_size = Some(locator.length);
    provenance.reader_kind = Some("vhd-fixed-range".into());
    let source = DataSource {
        id: id.clone(),
        name: format!("Nested VHD: {}", lineage.nested_file_path),
        kind: DataSourceKind::NestedRange,
        source_path: id.0.clone().into(),
        imported_at: chrono::Utc::now(),
        provenance,
    };
    let case_id = CaseId(parent.case_id.clone());
    let storage = persistence_source::control::source_storage(
        &id.0,
        Some(platform),
        Some("nested_range".into()),
    );
    DataSourceRepo::new(conn).insert_with_storage(&case_id, &source, &storage)?;
    let repo = NestedEvidenceRepo::new(conn);
    repo.insert_range(id, locator)?;
    repo.upsert(lineage)?;
    bind_nested_parent(conn, id, parent)?;
    Ok(())
}

fn bind_nested_parent(
    conn: &CaseWriteTx<'_>,
    derived_id: &DataSourceId,
    parent: &SourceRevisionRef,
) -> Result<(), NestedEvidenceError> {
    let revisions = SourceRevisionRepo::new(conn);
    revisions.require_current(parent)?;
    revisions
        .bind_inputs(&parent.case_id, &derived_id.0, std::slice::from_ref(parent))
        .map_err(Into::into)
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), NestedEvidenceError> {
    if cancel.load(Ordering::Acquire) {
        return Err(NestedEvidenceError::Cancelled);
    }
    Ok(())
}
