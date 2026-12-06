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

#[test]
fn session_reuses_its_source_scope_and_rejects_same_size_replacements() {
    let case = fixture::EvidenceCase::new();
    let evidence = case.temp.path().join("evidence");
    std::fs::create_dir(&evidence).unwrap();
    std::fs::write(evidence.join("note.txt"), b"abcdefgh").unwrap();
    let preview = std::sync::Arc::new(app_services::evidence::PreviewRuntimeRegistry::default());
    let service = EvidenceService::new(
        preview.clone(),
        std::sync::Arc::new(app_services::bitlocker_runtime::BitLockerUnlockRegistry::default()),
    );
    case.active
        .with_conn(|connection| {
            let source = case.source(
                connection,
                "source",
                &evidence,
                domain::DataSourceKind::LogicalDirectory,
            );
            fixture::entry(&source, "source", "note", "note.txt", 8);
            let handle = service
                .open(
                    connection,
                    &case.active.case_root,
                    &case.active.meta.id,
                    "ds:source:note",
                )
                .unwrap();
            let read = |offset| {
                service.read(
                    &case.active.meta.id,
                    &transport::dto::ViewerRangeRequestDto {
                        handle_id: handle.handle_id.clone(),
                        offset,
                        length: 4,
                    },
                )
            };
            assert_eq!(read(0).unwrap().raw_bytes, b"abcd");
            assert_eq!(read(4).unwrap().raw_bytes, b"efgh");
            assert_eq!(preview.stats().unwrap().session_count, 1);
            let revisions =
                persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
                    connection,
                );
            let (_, mut revision) = revisions.current(&case.active.meta.id.0, "source")?;
            std::fs::write(evidence.join("note.txt"), b"ABCDEFGH")?;
            revision.acquisition_id =
                domain::structure::AcquisitionId(format!("replacement:{}", uuid::Uuid::new_v4()));
            revisions.bind(&case.active.meta.id.0, "source", &revision, true)?;
            let error = read(4).unwrap_err();
            assert_eq!(
                transport::ServiceErrorCategory::code(&error),
                Some("EVIDENCE_BINDING_CHANGED")
            );
            assert!(read(8).is_err());
            assert!(service
                .close(&case.active.meta.id, &handle.handle_id)
                .unwrap());
            assert_eq!(preview.stats().unwrap().session_count, 0);
            Ok(())
        })
        .unwrap();
}

#[test]
fn logical_session_rejects_rewritten_bytes_without_a_database_change() {
    use std::io::Write;

    let case = fixture::EvidenceCase::new();
    let evidence = case.temp.path().join("evidence");
    std::fs::create_dir(&evidence).unwrap();
    let path = evidence.join("note.txt");
    std::fs::write(&path, b"abcdefgh").unwrap();
    let service = EvidenceService::new(
        std::sync::Arc::new(app_services::evidence::PreviewRuntimeRegistry::default()),
        std::sync::Arc::new(app_services::bitlocker_runtime::BitLockerUnlockRegistry::default()),
    );
    case.active
        .with_conn(|connection| {
            let source = case.source(
                connection,
                "source",
                &evidence,
                domain::DataSourceKind::LogicalDirectory,
            );
            fixture::entry(&source, "source", "note", "note.txt", 8);
            let handle = service
                .open(
                    connection,
                    &case.active.case_root,
                    &case.active.meta.id,
                    "ds:source:note",
                )
                .unwrap();
            let read = || {
                service.read(
                    &case.active.meta.id,
                    &transport::dto::ViewerRangeRequestDto {
                        handle_id: handle.handle_id.clone(),
                        offset: 0,
                        length: 4,
                    },
                )
            };
            assert_eq!(read().unwrap().raw_bytes, b"abcd");
            let modified = path.metadata()?.modified()?;
            let mut file = std::fs::OpenOptions::new().write(true).open(&path)?;
            file.write_all(b"ABCDEFGH")?;
            file.sync_all()?;
            file.set_times(std::fs::FileTimes::new().set_modified(modified))?;
            assert!(read().is_err());
            service
                .close(&case.active.meta.id, &handle.handle_id)
                .unwrap();
            Ok(())
        })
        .unwrap();
}
