#[path = "support/evidence_case.rs"]
mod fixture;

use domain::error::ServiceErrorCategory;
use domain::{
    structure::{AcquisitionId, SourceRevisionContent},
    DataSourceKind,
};
use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;

#[test]
fn stale_bitlocker_revision_is_rejected_before_volume_resolution() {
    let case = fixture::EvidenceCase::new();
    let image = case.temp.path().join("evidence.raw");
    std::fs::write(&image, vec![0_u8; 8192]).unwrap();
    case.active
        .with_write::<_, persistence_sqlite::DbError>(|connection| {
            let source = case.source(connection, "source", &image, DataSourceKind::Raw);
            let content = evidence_access::source_runtime::content::capture(
                &image,
                &DataSourceKind::Raw,
                &std::sync::atomic::AtomicBool::new(false),
            )
            .unwrap();
            let revisions = SourceRevisionRepo::new(connection);
            let expected = revisions.current(&case.active.meta.id.0, "source")?.0;
            let replacement = revisions.bind(
                &expected.case_id,
                &expected.source_id,
                &SourceRevisionContent::observed(
                    AcquisitionId("replacement".into()),
                    8192,
                    Some(content.metadata_identity()),
                ),
                true,
            )?;
            evidence_access::source_runtime::content::persist_registered_content(
                &source,
                &replacement,
                &content,
            )
            .unwrap();
            assert_ne!(expected, replacement);
            let error = app_services::bitlocker_service::resolve_bitlocker_volume(
                connection,
                &case.active.case_root,
                &expected,
                0,
            )
            .err()
            .unwrap();
            assert_eq!(error.code(), Some("EVIDENCE_BINDING_CHANGED"));
            let current_error = app_services::bitlocker_service::resolve_bitlocker_volume(
                connection,
                &case.active.case_root,
                &replacement,
                0,
            )
            .err()
            .unwrap();
            assert!(matches!(
                current_error,
                app_services::bitlocker_service::BitLockerServiceError::PartitionNotFound { .. }
            ));
            assert_eq!(
                revisions.current(&expected.case_id, &expected.source_id)?.0,
                replacement
            );
            Ok(())
        })
        .unwrap();
}
