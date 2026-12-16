use persistence_sqlite::CaseReadAccess;
#[path = "support/evidence_case.rs"]
mod fixture;

use app_services::evidence::{EvidenceContext, EvidenceService};

#[test]
fn search_scans_the_supplied_file_reference_and_closes_its_session() {
    let case = fixture::EvidenceCase::new();
    let evidence = case.temp.path().join("evidence");
    std::fs::create_dir(&evidence).unwrap();
    std::fs::write(evidence.join("note.bin"), b"alpha-needle-omega").unwrap();
    let registry = std::sync::Arc::new(app_services::evidence::PreviewRuntimeRegistry::default());
    let service = EvidenceService::new(
        registry.clone(),
        std::sync::Arc::new(evidence_access::bitlocker_runtime::BitLockerUnlockRegistry::default()),
    );
    case.active
        .with_write(|connection| -> persistence_sqlite::DbResult<_> {
            let source = case.building_source(
                connection,
                "source",
                &evidence,
                domain::DataSourceKind::LogicalDirectory,
            );
            fixture::entry(&source, "source", "file", "note.bin", 18);
            let reference = case.file_reference(connection, "ds:source:file");
            let result = service
                .scan(
                    &EvidenceContext {
                        connection: connection.read(),
                        case_root: &case.active.case_root,
                        case_id: &case.active.meta.id,
                    },
                    &reference,
                    b"needle",
                    10,
                    &std::sync::atomic::AtomicBool::new(false),
                    &mut |_| {},
                )
                .unwrap();
            assert_eq!(result.matches, [6]);
            assert!(!result.cancelled);
            assert_eq!(registry.stats().unwrap().session_count, 0);
            Ok(())
        })
        .unwrap();
}

#[test]
fn search_rejects_another_catalog_generation_before_creating_a_session() {
    let case = fixture::EvidenceCase::new();
    let evidence = case.temp.path().join("evidence");
    std::fs::create_dir(&evidence).unwrap();
    std::fs::write(evidence.join("note.bin"), b"alpha-needle-omega").unwrap();
    let registry = std::sync::Arc::new(app_services::evidence::PreviewRuntimeRegistry::default());
    let service = EvidenceService::new(
        registry.clone(),
        std::sync::Arc::new(evidence_access::bitlocker_runtime::BitLockerUnlockRegistry::default()),
    );
    case.active
        .with_write(|connection| -> persistence_sqlite::DbResult<_> {
            let source = case.building_source(
                connection,
                "source",
                &evidence,
                domain::DataSourceKind::LogicalDirectory,
            );
            fixture::entry(&source, "source", "file", "note.bin", 18);
            let reference = case.file_reference(connection, "ds:source:file");
            let stale = domain::evidence_lineage::EvidenceRef::file(
                domain::evidence_lineage::GenerationRef::new(
                    reference.source().unwrap().clone(),
                    "another-catalog",
                )
                .unwrap(),
                domain::FileEntryId("file".into()),
            )
            .unwrap();
            assert!(service
                .scan(
                    &EvidenceContext {
                        connection: connection.read(),
                        case_root: &case.active.case_root,
                        case_id: &case.active.meta.id,
                    },
                    &stale,
                    b"needle",
                    10,
                    &std::sync::atomic::AtomicBool::new(false),
                    &mut |_| panic!("stale scan cannot progress"),
                )
                .is_err());
            assert_eq!(registry.stats().unwrap().session_count, 0);
            Ok(())
        })
        .unwrap();
}
