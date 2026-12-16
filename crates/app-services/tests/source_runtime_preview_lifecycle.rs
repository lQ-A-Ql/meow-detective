#[path = "support/evidence_case.rs"]
mod fixture;

use app_services::evidence::{EvidenceService, PreviewRuntimeRegistry};
use domain::{evidence_io::FileRangeRequest, DataSourceId, DataSourceKind};
use source_kernel::source_runtime::binding_for_scope;
use source_kernel::source_runtime::SourceReadScope;
use std::{sync::Arc, time::Duration};

struct OpenedPreview {
    case: fixture::EvidenceCase,
    registry: Arc<PreviewRuntimeRegistry>,
    service: EvidenceService,
    scope: SourceReadScope,
    handle: domain::evidence_io::OpenedFile,
    reference: domain::evidence_lineage::EvidenceRef,
}

fn open_preview() -> OpenedPreview {
    let case = fixture::EvidenceCase::new();
    let directory = case.temp.path().join("source");
    std::fs::create_dir(&directory).unwrap();
    let file = directory.join("evidence.txt");
    std::fs::write(&file, b"evidence").unwrap();
    let registry = Arc::new(PreviewRuntimeRegistry::default());
    let service = EvidenceService::new(
        registry.clone(),
        Arc::new(evidence_access::bitlocker_runtime::BitLockerUnlockRegistry::default()),
    );
    let (scope, handle, reference) = case
        .active
        .with_write(|connection| -> persistence_sqlite::DbResult<_> {
            let source = case.building_source(
                connection,
                "source",
                &directory,
                DataSourceKind::LogicalDirectory,
            );
            fixture::entry(&source, "source", "file", "evidence.txt", 8);
            let reference = case.file_reference(connection, "ds:source:file");
            let scope = evidence_access::structure_access::acquire_registered_scope(
                connection,
                &case.active.case_root,
                reference.source().unwrap(),
            )
            .unwrap()
            .with_backing_files(std::slice::from_ref(&file))
            .unwrap();
            let handle = service
                .open(
                    connection,
                    &case.active.case_root,
                    &case.active.meta.id,
                    &reference,
                    None,
                )
                .unwrap();
            Ok((scope, handle, reference))
        })
        .unwrap();
    OpenedPreview {
        case,
        registry,
        service,
        scope,
        handle,
        reference,
    }
}

fn read(
    preview: &OpenedPreview,
    handle_id: &str,
) -> Result<Vec<u8>, app_services::evidence::FileServiceError> {
    preview
        .service
        .read(
            &preview.case.active.meta.id,
            &FileRangeRequest {
                handle_id: handle_id.into(),
                offset: 0,
                length: 8,
            },
        )
        .map(|result| result.range.raw_bytes)
}

#[test]
fn refreshing_real_preview_releases_old_handle_and_preserves_the_original_read_scope() {
    let preview = open_preview();
    let case = &preview.case.active.meta.id;
    let expected = binding_for_scope(&preview.scope);
    assert_eq!(
        read(&preview, &preview.handle.info.handle_id).unwrap(),
        b"evidence"
    );
    let active = preview
        .registry
        .get_session(&case.0, &preview.handle.info.handle_id)
        .unwrap();
    let opening = preview
        .registry
        .begin_session(case, &DataSourceId("source".into()))
        .unwrap();
    preview.registry.refresh_source(&case.0, "source").unwrap();
    assert!(read(&preview, &preview.handle.info.handle_id).is_err());
    assert_eq!(preview.registry.stats().unwrap().session_count, 0);
    assert_eq!(active.read_range(0, 8).unwrap(), b"evidence");
    preview.scope.validate_full().unwrap();
    assert_eq!(binding_for_scope(&preview.scope), expected);
    assert!(!preview
        .registry
        .retire_source_preview_only_and_drain(&case.0, "source", Duration::ZERO)
        .unwrap());
    drop(active);
    assert!(!preview
        .registry
        .retire_source_preview_only_and_drain(&case.0, "source", Duration::ZERO)
        .unwrap());
    drop(opening);
    assert!(preview
        .registry
        .retire_source_preview_only_and_drain(&case.0, "source", Duration::ZERO)
        .unwrap());
    preview.scope.validate_cached().unwrap();
    preview
        .registry
        .reactivate_source(&case.0, "source")
        .unwrap();
    let current = preview
        .case
        .active
        .with_write(|connection| -> persistence_sqlite::DbResult<_> {
            Ok(preview
                .service
                .open(
                    connection,
                    &preview.case.active.case_root,
                    case,
                    &preview.reference,
                    None,
                )
                .unwrap())
        })
        .unwrap();
    assert_eq!(
        read(&preview, &current.info.handle_id).unwrap(),
        b"evidence"
    );
    assert!(preview
        .service
        .close(case, &current.info.handle_id)
        .unwrap());
}

#[test]
fn source_retirement_revokes_the_scope_that_survived_preview_refresh() {
    let preview = open_preview();
    let case = &preview.case.active.meta.id;
    preview.registry.refresh_source(&case.0, "source").unwrap();
    preview.scope.validate_full().unwrap();
    assert!(preview
        .registry
        .retire_source_and_drain(&case.0, "source", Duration::ZERO)
        .unwrap());
    assert!(preview.scope.validate_cached().is_err());
    preview
        .registry
        .reactivate_source(&case.0, "source")
        .unwrap();
    assert!(preview.scope.validate_full().is_err());
    assert!(read(&preview, &preview.handle.info.handle_id).is_err());
}
