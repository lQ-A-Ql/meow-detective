#[path = "support/evidence_case.rs"]
mod fixture;

use app_services::evidence::EvidenceService;

#[test]
fn evidence_service_reads_and_closes_one_session() {
    let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.codex-tmp/evidence-capability");
    std::fs::create_dir_all(&workspace).unwrap();
    let temp = tempfile::tempdir_in(workspace).unwrap();
    let active = app_services::case_service::create_case(
        &temp.path().join("cases"),
        "evidence-capability",
        None,
    )
    .unwrap();
    let case = fixture::EvidenceCase { temp, active };
    let evidence = case.temp.path().join("evidence");
    std::fs::create_dir(&evidence).unwrap();
    std::fs::write(evidence.join("note.txt"), b"evidence").unwrap();
    let preview = std::sync::Arc::new(app_services::evidence::PreviewRuntimeRegistry::default());
    let bitlocker =
        std::sync::Arc::new(app_services::bitlocker_runtime::BitLockerUnlockRegistry::default());
    let service = EvidenceService::new(preview, bitlocker);

    case.active
        .with_conn(|conn| {
            let source = case.source(
                conn,
                "source-a",
                &evidence,
                domain::DataSourceKind::LogicalDirectory,
            );
            fixture::entry(&source, "source-a", "file-1", "note.txt", 8);
            let file_id = source_kernel::source_db::GlobalFileId::new(
                domain::DataSourceId("source-a".into()),
                domain::FileEntryId("file-1".into()),
            )
            .encode()
            .0;
            let handle = service
                .open(conn, &case.active.case_root, &case.active.meta.id, &file_id)
                .unwrap();
            let bytes = service
                .read(
                    conn,
                    &case.active.case_root,
                    &case.active.meta.id,
                    &transport::dto::ViewerRangeRequestDto {
                        handle_id: handle.handle_id.clone(),
                        offset: 0,
                        length: 8,
                    },
                )
                .unwrap();
            assert_eq!(bytes.raw_bytes, b"evidence");
            assert!(bytes.eof);
            assert!(!service
                .close(&domain::CaseId("other-case".into()), &handle.handle_id)
                .unwrap());
            assert_eq!(
                service
                    .session_metadata(&case.active.meta.id, &handle.handle_id)
                    .unwrap()
                    .0,
                8
            );
            assert!(service
                .close(&case.active.meta.id, &handle.handle_id)
                .unwrap());
            let error = service
                .read(
                    conn,
                    &case.active.case_root,
                    &case.active.meta.id,
                    &transport::dto::ViewerRangeRequestDto {
                        handle_id: handle.handle_id.clone(),
                        offset: 0,
                        length: 8,
                    },
                )
                .unwrap_err();
            assert!(matches!(
                error,
                app_services::evidence::FileServiceError::NotFound(_)
            ));
            assert!(!service
                .close(&case.active.meta.id, &handle.handle_id)
                .unwrap());
            Ok(())
        })
        .unwrap();
}
