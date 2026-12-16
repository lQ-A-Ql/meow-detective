#[path = "support/evidence_case.rs"]
mod fixture;

use app_services::evidence::EvidenceService;
use domain::evidence_io::FileRangeRequest;
use prost::Message;
use transport::{
    proto::meow::{common::v1 as common, viewer::v1 as wire},
    CommandError,
};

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
        std::sync::Arc::new(evidence_access::bitlocker_runtime::BitLockerUnlockRegistry::default());
    let service = EvidenceService::new(preview, bitlocker);

    case.active
        .with_write::<_, persistence_sqlite::DbError>(|conn| {
            let source = case.building_source(
                conn,
                "source-a",
                &evidence,
                domain::DataSourceKind::LogicalDirectory,
            );
            fixture::entry(&source, "source-a", "file-1", "note.txt", 8);
            let file_id = persistence_source::control::GlobalFileId::new(
                domain::DataSourceId("source-a".into()),
                domain::FileEntryId("file-1".into()),
            )
            .encode()
            .0;
            let handle = service
                .open(
                    conn,
                    &case.active.case_root,
                    &case.active.meta.id,
                    &case.file_reference(conn, &file_id),
                    None,
                )
                .unwrap();
            let bytes = service
                .read(
                    &case.active.meta.id,
                    &FileRangeRequest {
                        handle_id: handle.info.handle_id.clone(),
                        offset: 0,
                        length: 8,
                    },
                )
                .unwrap();
            assert_eq!(bytes.range.raw_bytes, b"evidence");
            assert!(bytes.range.eof);
            assert_eq!(bytes.source_revision, handle.binding.capture().source);
            assert_eq!(bytes.file_id, file_id);
            assert_eq!(bytes.size, handle.info.size);
            assert!(!service
                .close(&domain::CaseId("other-case".into()), &handle.info.handle_id)
                .unwrap());
            assert_eq!(
                service
                    .session_metadata(&case.active.meta.id, &handle.info.handle_id)
                    .unwrap()
                    .0,
                8
            );
            assert!(service
                .close(&case.active.meta.id, &handle.info.handle_id)
                .unwrap());
            let error = service
                .read(
                    &case.active.meta.id,
                    &FileRangeRequest {
                        handle_id: handle.info.handle_id.clone(),
                        offset: 0,
                        length: 8,
                    },
                )
                .unwrap_err();
            assert!(matches!(
                error,
                app_services::evidence::FileServiceError::Session(
                    evidence_access::file_service::EvidenceSessionError::Closed
                )
            ));
            assert!(!service
                .close(&case.active.meta.id, &handle.info.handle_id)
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
        std::sync::Arc::new(evidence_access::bitlocker_runtime::BitLockerUnlockRegistry::default()),
    );
    case.active
        .with_write::<_, persistence_sqlite::DbError>(|connection| {
            let source = case.building_source(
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
                    &case.file_reference(connection, "ds:source:note"),
                    None,
                )
                .unwrap();
            let read = |offset| {
                service.read(
                    &case.active.meta.id,
                    &FileRangeRequest {
                        handle_id: handle.info.handle_id.clone(),
                        offset,
                        length: 4,
                    },
                )
            };
            assert_eq!(read(0).unwrap().range.raw_bytes, b"abcd");
            assert_eq!(read(4).unwrap().range.raw_bytes, b"efgh");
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
                domain::error::ServiceErrorCategory::code(&error),
                Some("EVIDENCE_BINDING_CHANGED")
            );
            assert!(read(8).is_err());
            assert!(service
                .close(&case.active.meta.id, &handle.info.handle_id)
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
        std::sync::Arc::new(evidence_access::bitlocker_runtime::BitLockerUnlockRegistry::default()),
    );
    case.active
        .with_write::<_, persistence_sqlite::DbError>(|connection| {
            let source = case.building_source(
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
                    &case.file_reference(connection, "ds:source:note"),
                    None,
                )
                .unwrap();
            let read = || {
                service.read(
                    &case.active.meta.id,
                    &FileRangeRequest {
                        handle_id: handle.info.handle_id.clone(),
                        offset: 0,
                        length: 4,
                    },
                )
            };
            assert_eq!(read().unwrap().range.raw_bytes, b"abcd");
            let modified = path.metadata()?.modified()?;
            let mut file = std::fs::OpenOptions::new().write(true).open(&path)?;
            file.write_all(b"ABCDEFGH")?;
            file.sync_all()?;
            file.set_times(std::fs::FileTimes::new().set_modified(modified))?;
            assert!(read().is_err());
            service
                .close(&case.active.meta.id, &handle.info.handle_id)
                .unwrap();
            Ok(())
        })
        .unwrap();
}

#[test]
fn real_viewer_ranges_round_trip_protobuf_at_three_chunk_sizes() {
    let bytes = (0..1024 * 1024 + 79)
        .map(|index| ((index * 31 + index / 8191) % 251) as u8)
        .collect::<Vec<_>>();
    let case = logical_case(&bytes);
    let (service, preview) = evidence_service();
    let connection = case.active.write_session().unwrap();
    let request = wire::OpenFileHandleRequest {
        file_ref: Some(
            transport::evidence_reference::to_proto(
                &case.file_reference(&*connection, "ds:viewer-source:note.bin"),
            )
            .unwrap(),
        ),
        expected_session_binding: None,
    };
    let decoded = wire::OpenFileHandleRequest::decode(request.encode_to_vec().as_slice()).unwrap();
    let (file_id, expected) = transport::viewer::open_request(decoded).unwrap();
    let opened = service
        .open(
            &*connection,
            &case.active.case_root,
            &case.active.meta.id,
            &file_id,
            expected.as_ref(),
        )
        .unwrap();
    let response = transport::viewer::opened_response(Ok(opened.clone()));
    let decoded = wire::OpenFileHandleResponse::decode(response.as_slice()).unwrap();
    let Some(wire::open_file_handle_response::Result::Value(handle)) = decoded.result else {
        panic!("real source must open");
    };
    assert_eq!(handle.size, bytes.len() as u64);
    assert_eq!(handle.handle_id, opened.info.handle_id);
    assert_eq!(
        transport::binding::from_proto(&handle.binding.unwrap()).unwrap(),
        opened.binding
    );
    for length in [4096, 64 * 1024, 1024 * 1024] {
        let range = encoded_real_read(
            &service,
            &case,
            wire::ReadFileRangeRequest {
                handle_id: opened.info.handle_id.clone(),
                offset: 37,
                length,
            },
        );
        assert_eq!(range.offset, 37);
        assert_eq!(range.data, bytes[37..37 + length as usize]);
        assert!(!range.eof);
        let source = range.source_revision.unwrap();
        assert_eq!(source.case_id, case.active.meta.id.0);
        assert_eq!(source.source_id, "viewer-source");
        assert_eq!(source.revision, opened.binding.capture().source.revision);
    }
    let tail = encoded_real_read(
        &service,
        &case,
        wire::ReadFileRangeRequest {
            handle_id: opened.info.handle_id.clone(),
            offset: bytes.len() as u64 - 16,
            length: 64,
        },
    );
    assert_eq!(tail.data, bytes[bytes.len() - 16..]);
    assert!(tail.eof);
    let closed = service.close(&case.active.meta.id, &opened.info.handle_id);
    let encoded =
        transport::viewer::closed_response(closed.map_err(CommandError::from_typed_service_error));
    let decoded = wire::CloseFileHandleResponse::decode(encoded.as_slice()).unwrap();
    assert_eq!(
        decoded.result,
        Some(wire::close_file_handle_response::Result::Value(
            wire::CloseFileHandleResult { closed: true }
        ))
    );
    assert_eq!(preview.stats().unwrap().session_count, 0);
}

#[test]
fn real_viewer_eof_round_trip_preserves_offsets_above_javascript_integer_precision() {
    let case = logical_case(b"evidence");
    let (service, preview) = evidence_service();
    let connection = case.active.write_session().unwrap();
    let opened = service
        .open(
            &*connection,
            &case.active.case_root,
            &case.active.meta.id,
            &case.file_reference(&*connection, "ds:viewer-source:note.bin"),
            None,
        )
        .unwrap();
    for offset in [9_007_199_254_740_993, u64::MAX] {
        let response = encoded_real_read(
            &service,
            &case,
            wire::ReadFileRangeRequest {
                handle_id: opened.info.handle_id.clone(),
                offset,
                length: 4096,
            },
        );
        assert_eq!(response.offset, offset);
        assert!(response.data.is_empty());
        assert!(response.eof);
        let source = response.source_revision.unwrap();
        assert_eq!(source.case_id, opened.binding.capture().source.case_id);
        assert_eq!(source.source_id, opened.binding.capture().source.source_id);
        assert_eq!(source.revision, opened.binding.capture().source.revision);
    }
    service
        .close(&case.active.meta.id, &opened.info.handle_id)
        .unwrap();
    assert_eq!(preview.stats().unwrap().session_count, 0);
}

#[test]
fn rejected_expected_binding_releases_the_new_session_and_preserves_existing_session() {
    let case = logical_case(b"evidence");
    let (service, preview) = evidence_service();
    let connection = case.active.write_session().unwrap();
    let opened = service
        .open(
            &*connection,
            &case.active.case_root,
            &case.active.meta.id,
            &case.file_reference(&*connection, "ds:viewer-source:note.bin"),
            None,
        )
        .unwrap();
    let mismatch = domain::structure::SourceBinding::new(
        opened.binding.capture().clone(),
        if opened.binding.scope_fingerprint() == "ab".repeat(32) {
            "cd".repeat(32)
        } else {
            "ab".repeat(32)
        },
        opened.binding.generation_identity(),
        opened.binding.dependencies().to_vec(),
    )
    .unwrap();
    let request = wire::OpenFileHandleRequest {
        file_ref: Some(
            transport::evidence_reference::to_proto(
                &case.file_reference(&*connection, "ds:viewer-source:note.bin"),
            )
            .unwrap(),
        ),
        expected_session_binding: Some(transport::binding::to_proto(&mismatch).unwrap()),
    };
    let request = wire::OpenFileHandleRequest::decode(request.encode_to_vec().as_slice()).unwrap();
    let (file_id, expected) = transport::viewer::open_request(request).unwrap();
    let error = service
        .open(
            &*connection,
            &case.active.case_root,
            &case.active.meta.id,
            &file_id,
            expected.as_ref(),
        )
        .unwrap_err();
    assert_eq!(preview.stats().unwrap().session_count, 1);
    let encoded =
        transport::viewer::opened_response(Err(CommandError::from_typed_service_error(error)));
    let decoded = wire::OpenFileHandleResponse::decode(encoded.as_slice()).unwrap();
    let Some(wire::open_file_handle_response::Result::Error(error)) = decoded.result else {
        panic!("mismatched binding must return an error");
    };
    assert_eq!(error.code, "EVIDENCE_BINDING_CHANGED");
    assert_eq!(error.category, common::ErrorCategory::Validation as i32);
    assert!(error.retryable);
    assert!(!error.message.is_empty());
    let bytes = encoded_real_read(
        &service,
        &case,
        wire::ReadFileRangeRequest {
            handle_id: opened.info.handle_id.clone(),
            offset: 0,
            length: 8,
        },
    );
    assert_eq!(bytes.data, b"evidence");
    service
        .close(&case.active.meta.id, &opened.info.handle_id)
        .unwrap();
    assert_eq!(preview.stats().unwrap().session_count, 0);
}

#[test]
fn unchanged_logical_file_reopens_with_its_original_binding() {
    let case = logical_case(b"evidence");
    let (service, preview) = evidence_service();
    let connection = case.active.write_session().unwrap();
    let opened = service
        .open(
            &*connection,
            &case.active.case_root,
            &case.active.meta.id,
            &case.file_reference(&*connection, "ds:viewer-source:note.bin"),
            None,
        )
        .unwrap();
    assert!(service
        .close(&case.active.meta.id, &opened.info.handle_id)
        .unwrap());
    assert_eq!(preview.stats().unwrap().session_count, 0);
    let reopened = service
        .open(
            &*connection,
            &case.active.case_root,
            &case.active.meta.id,
            &case.file_reference(&*connection, "ds:viewer-source:note.bin"),
            Some(&opened.binding),
        )
        .unwrap();
    assert_ne!(reopened.info.handle_id, opened.info.handle_id);
    assert_eq!(reopened.binding, opened.binding);
    let range = service
        .read(
            &case.active.meta.id,
            &FileRangeRequest {
                handle_id: reopened.info.handle_id.clone(),
                offset: 0,
                length: 8,
            },
        )
        .unwrap();
    assert_eq!(range.range.raw_bytes, b"evidence");
    assert_eq!(range.source_revision, opened.binding.capture().source);
    service
        .close(&case.active.meta.id, &reopened.info.handle_id)
        .unwrap();
    assert_eq!(preview.stats().unwrap().session_count, 0);
}

#[test]
fn rewritten_logical_file_rejects_original_binding_after_close_and_restored_mtime() {
    use std::io::Write;

    let case = logical_case(b"evidence");
    let (service, preview) = evidence_service();
    let connection = case.active.write_session().unwrap();
    let opened = service
        .open(
            &*connection,
            &case.active.case_root,
            &case.active.meta.id,
            &case.file_reference(&*connection, "ds:viewer-source:note.bin"),
            None,
        )
        .unwrap();
    service
        .close(&case.active.meta.id, &opened.info.handle_id)
        .unwrap();
    assert_eq!(preview.stats().unwrap().session_count, 0);
    let path = case.temp.path().join("viewer-evidence/note.bin");
    let modified = path.metadata().unwrap().modified().unwrap();
    let mut file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.write_all(b"EVIDENCE").unwrap();
    file.sync_all().unwrap();
    file.set_times(std::fs::FileTimes::new().set_modified(modified))
        .unwrap();
    drop(file);
    assert_eq!(path.metadata().unwrap().modified().unwrap(), modified);
    assert_eq!(std::fs::read(&path).unwrap(), b"EVIDENCE");
    let error = service
        .open(
            &*connection,
            &case.active.case_root,
            &case.active.meta.id,
            &case.file_reference(&*connection, "ds:viewer-source:note.bin"),
            Some(&opened.binding),
        )
        .unwrap_err();
    assert_eq!(
        domain::error::ServiceErrorCategory::code(&error),
        Some("EVIDENCE_BINDING_CHANGED")
    );
    assert_eq!(preview.stats().unwrap().session_count, 0);
}

#[test]
fn rewritten_archive_rejects_original_binding_after_close_and_restored_mtime() {
    use std::io::Write;

    let case = fixture::EvidenceCase::new();
    let path = case.temp.path().join("payload.gz");
    let compressed = gzip_bytes(b"evidence");
    std::fs::write(&path, &compressed).unwrap();
    case.active
        .with_write::<_, persistence_sqlite::DbError>(|connection| {
            let source = case.building_source(
                connection,
                "viewer-archive",
                &path,
                domain::DataSourceKind::LogicalArchive,
            );
            fixture::entry(&source, "viewer-archive", "viewer-file", "payload", 8);
            Ok(())
        })
        .unwrap();
    let (service, preview) = evidence_service();
    let connection = case.active.write_session().unwrap();
    let opened = service
        .open(
            &*connection,
            &case.active.case_root,
            &case.active.meta.id,
            &case.file_reference(&*connection, "ds:viewer-archive:viewer-file"),
            None,
        )
        .unwrap();
    let range = service
        .read(
            &case.active.meta.id,
            &FileRangeRequest {
                handle_id: opened.info.handle_id.clone(),
                offset: 0,
                length: 8,
            },
        )
        .unwrap();
    assert_eq!(range.range.raw_bytes, b"evidence");
    service
        .close(&case.active.meta.id, &opened.info.handle_id)
        .unwrap();
    let modified = path.metadata().unwrap().modified().unwrap();
    let replacement = gzip_bytes(b"EVIDENCE");
    assert_eq!(replacement.len(), compressed.len());
    let mut file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.write_all(&replacement).unwrap();
    file.sync_all().unwrap();
    file.set_times(std::fs::FileTimes::new().set_modified(modified))
        .unwrap();
    drop(file);
    assert_eq!(path.metadata().unwrap().modified().unwrap(), modified);
    assert_eq!(path.metadata().unwrap().len(), compressed.len() as u64);
    let error = service
        .open(
            &*connection,
            &case.active.case_root,
            &case.active.meta.id,
            &case.file_reference(&*connection, "ds:viewer-archive:viewer-file"),
            Some(&opened.binding),
        )
        .unwrap_err();
    assert_eq!(
        domain::error::ServiceErrorCategory::code(&error),
        Some("EVIDENCE_BINDING_CHANGED")
    );
    assert_eq!(preview.stats().unwrap().session_count, 0);
}

#[test]
fn real_viewer_range_failures_round_trip_without_removing_the_live_session() {
    let case = logical_case(b"evidence");
    let (service, preview) = evidence_service();
    let connection = case.active.write_session().unwrap();
    let opened = service
        .open(
            &*connection,
            &case.active.case_root,
            &case.active.meta.id,
            &case.file_reference(&*connection, "ds:viewer-source:note.bin"),
            None,
        )
        .unwrap();
    for request in [
        wire::ReadFileRangeRequest {
            handle_id: " \t".into(),
            offset: 0,
            length: 4096,
        },
        wire::ReadFileRangeRequest {
            handle_id: opened.info.handle_id.clone(),
            offset: 0,
            length: 0,
        },
    ] {
        let request =
            wire::ReadFileRangeRequest::decode(request.encode_to_vec().as_slice()).unwrap();
        let request = transport::viewer::range_request(request);
        let result = service
            .read(&case.active.meta.id, &request)
            .map_err(CommandError::from_typed_service_error);
        let encoded = transport::viewer::range_response(result);
        let decoded = wire::ReadFileRangeResponse::decode(encoded.as_slice()).unwrap();
        let Some(wire::read_file_range_response::Result::Error(error)) = decoded.result else {
            panic!("invalid range must return an error");
        };
        assert_eq!(error.category, common::ErrorCategory::Validation as i32);
        assert!(!error.code.is_empty());
        assert!(!error.message.is_empty());
        assert_eq!(preview.stats().unwrap().session_count, 1);
    }
    service
        .close(&case.active.meta.id, &opened.info.handle_id)
        .unwrap();
    let result = service
        .read(
            &case.active.meta.id,
            &FileRangeRequest {
                handle_id: opened.info.handle_id,
                offset: 0,
                length: 8,
            },
        )
        .map_err(CommandError::from_typed_service_error);
    let encoded = transport::viewer::range_response(result);
    let decoded = wire::ReadFileRangeResponse::decode(encoded.as_slice()).unwrap();
    let Some(wire::read_file_range_response::Result::Error(error)) = decoded.result else {
        panic!("closed handle must return an error");
    };
    assert_eq!(error.code, "EVIDENCE_SESSION_CLOSED");
    assert_eq!(error.category, common::ErrorCategory::Validation as i32);
    assert!(!error.retryable);
    assert_eq!(preview.stats().unwrap().session_count, 0);
}

#[test]
fn closing_a_real_session_allows_its_existing_lease_to_finish() {
    let case = logical_case(b"evidence");
    let (service, preview) = evidence_service();
    let connection = case.active.write_session().unwrap();
    let opened = service
        .open(
            &*connection,
            &case.active.case_root,
            &case.active.meta.id,
            &case.file_reference(&*connection, "ds:viewer-source:note.bin"),
            None,
        )
        .unwrap();
    let lease = preview
        .get_session(&case.active.meta.id.0, &opened.info.handle_id)
        .unwrap();
    assert!(service
        .close(&case.active.meta.id, &opened.info.handle_id)
        .unwrap());
    assert_eq!(preview.stats().unwrap().session_count, 0);
    assert_eq!(lease.read_range(0, 8).unwrap(), b"evidence");
    let error = service
        .read(
            &case.active.meta.id,
            &FileRangeRequest {
                handle_id: opened.info.handle_id.clone(),
                offset: 0,
                length: 8,
            },
        )
        .unwrap_err();
    assert_eq!(
        domain::error::ServiceErrorCategory::code(&error),
        Some("EVIDENCE_SESSION_CLOSED")
    );
    assert!(!preview
        .retire_case_and_drain(&case.active.meta.id.0, std::time::Duration::ZERO)
        .unwrap());
    drop(lease);
    assert!(preview
        .retire_case_and_drain(&case.active.meta.id.0, std::time::Duration::ZERO)
        .unwrap());
    assert!(!service
        .close(&case.active.meta.id, &opened.info.handle_id)
        .unwrap());
}

#[test]
fn idle_real_session_expires_and_ended_status_has_a_bounded_lifetime() {
    let case = logical_case(b"evidence");
    let (service, preview) = evidence_service_with_limits(std::time::Duration::from_millis(250), 2);
    let connection = case.active.write_session().unwrap();
    let opened = service
        .open(
            &*connection,
            &case.active.case_root,
            &case.active.meta.id,
            &case.file_reference(&*connection, "ds:viewer-source:note.bin"),
            None,
        )
        .unwrap();
    let request = FileRangeRequest {
        handle_id: opened.info.handle_id.clone(),
        offset: 0,
        length: 8,
    };
    std::thread::sleep(std::time::Duration::from_millis(300));
    let error = service.read(&case.active.meta.id, &request).unwrap_err();
    assert_eq!(
        domain::error::ServiceErrorCategory::code(&error),
        Some("EVIDENCE_SESSION_EXPIRED")
    );
    let stats = preview.stats().unwrap();
    assert_eq!(stats.session_count, 0);
    assert_eq!(stats.ended_session_count, 1);
    assert!(!service
        .close(&case.active.meta.id, &opened.info.handle_id)
        .unwrap());
    let wrong_case = service
        .read(&domain::CaseId("another-case".into()), &request)
        .unwrap_err();
    assert_eq!(
        domain::error::ServiceErrorCategory::code(&wrong_case),
        Some("EVIDENCE_SESSION_INVALID")
    );
    std::thread::sleep(std::time::Duration::from_millis(300));
    let error = service.read(&case.active.meta.id, &request).unwrap_err();
    assert_eq!(
        domain::error::ServiceErrorCategory::code(&error),
        Some("EVIDENCE_SESSION_INVALID")
    );
    assert_eq!(preview.stats().unwrap().ended_session_count, 0);
}

#[test]
fn real_session_capacity_reclaims_the_old_handle_and_keeps_its_leased_read_valid() {
    let case = logical_case(b"evidence");
    let (service, preview) = evidence_service_with_limits(std::time::Duration::from_secs(60), 1);
    let connection = case.active.write_session().unwrap();
    let open = || {
        service
            .open(
                &*connection,
                &case.active.case_root,
                &case.active.meta.id,
                &case.file_reference(&*connection, "ds:viewer-source:note.bin"),
                None,
            )
            .unwrap()
    };
    let first = open();
    let lease = preview
        .get_session(&case.active.meta.id.0, &first.info.handle_id)
        .unwrap();
    let second = open();
    assert_ne!(first.info.handle_id, second.info.handle_id);
    let error = service
        .read(
            &case.active.meta.id,
            &FileRangeRequest {
                handle_id: first.info.handle_id.clone(),
                offset: 0,
                length: 8,
            },
        )
        .unwrap_err();
    assert_eq!(
        domain::error::ServiceErrorCategory::code(&error),
        Some("EVIDENCE_SESSION_EXPIRED")
    );
    assert_eq!(lease.read_range(0, 8).unwrap(), b"evidence");
    let current = service
        .read(
            &case.active.meta.id,
            &FileRangeRequest {
                handle_id: second.info.handle_id.clone(),
                offset: 0,
                length: 8,
            },
        )
        .unwrap();
    assert_eq!(current.file_id, "ds:viewer-source:note.bin");
    assert_eq!(current.size, 8);
    assert_eq!(current.source_revision, second.binding.capture().source);
    assert_eq!(current.range.raw_bytes, b"evidence");
    assert_eq!(preview.stats().unwrap().session_count, 1);
    assert!(!service
        .close(&case.active.meta.id, &first.info.handle_id)
        .unwrap());
    service
        .close(&case.active.meta.id, &second.info.handle_id)
        .unwrap();
    drop(lease);
    assert_eq!(preview.stats().unwrap().session_count, 0);
}

#[test]
fn real_session_status_does_not_disclose_handles_from_another_case() {
    let case = logical_case(b"evidence");
    let (service, preview) = evidence_service();
    let connection = case.active.write_session().unwrap();
    let opened = service
        .open(
            &*connection,
            &case.active.case_root,
            &case.active.meta.id,
            &case.file_reference(&*connection, "ds:viewer-source:note.bin"),
            None,
        )
        .unwrap();
    let wrong_case = domain::CaseId("another-case".into());
    let request = FileRangeRequest {
        handle_id: opened.info.handle_id.clone(),
        offset: 0,
        length: 8,
    };
    for closed in [false, true] {
        if closed {
            assert!(service
                .close(&case.active.meta.id, &opened.info.handle_id)
                .unwrap());
        }
        assert!(!service.close(&wrong_case, &opened.info.handle_id).unwrap());
        let error = service.read(&wrong_case, &request).unwrap_err();
        assert_eq!(
            domain::error::ServiceErrorCategory::code(&error),
            Some("EVIDENCE_SESSION_INVALID")
        );
    }
    assert_eq!(preview.stats().unwrap().session_count, 0);
}

fn logical_case(bytes: &[u8]) -> fixture::EvidenceCase {
    let case = fixture::EvidenceCase::new();
    let evidence = case.temp.path().join("viewer-evidence");
    std::fs::create_dir(&evidence).unwrap();
    std::fs::write(evidence.join("note.bin"), bytes).unwrap();
    case.active
        .with_write::<_, persistence_sqlite::DbError>(|connection| {
            let source = case.building_source(
                connection,
                "viewer-source",
                &evidence,
                domain::DataSourceKind::LogicalDirectory,
            );
            fixture::entry(
                &source,
                "viewer-source",
                "note.bin",
                "note.bin",
                bytes.len() as u64,
            );
            Ok(())
        })
        .unwrap();
    case
}

fn gzip_bytes(bytes: &[u8]) -> Vec<u8> {
    use std::io::Write;

    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::none());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

fn evidence_service() -> (
    EvidenceService,
    std::sync::Arc<app_services::evidence::PreviewRuntimeRegistry>,
) {
    evidence_service_with_limits(std::time::Duration::from_secs(30 * 60), 32)
}

fn evidence_service_with_limits(
    ttl: std::time::Duration,
    max_sessions: usize,
) -> (
    EvidenceService,
    std::sync::Arc<app_services::evidence::PreviewRuntimeRegistry>,
) {
    let preview = std::sync::Arc::new(app_services::evidence::PreviewRuntimeRegistry::new(
        ttl,
        max_sessions,
        1,
    ));
    let service = EvidenceService::new(
        preview.clone(),
        std::sync::Arc::new(evidence_access::bitlocker_runtime::BitLockerUnlockRegistry::default()),
    );
    (service, preview)
}

fn encoded_real_read(
    service: &EvidenceService,
    case: &fixture::EvidenceCase,
    request: wire::ReadFileRangeRequest,
) -> wire::FileRange {
    let request = wire::ReadFileRangeRequest::decode(request.encode_to_vec().as_slice()).unwrap();
    let request = transport::viewer::range_request(request);
    let result = service
        .read(&case.active.meta.id, &request)
        .map_err(CommandError::from_typed_service_error);
    let encoded = transport::viewer::range_response(result);
    let decoded = wire::ReadFileRangeResponse::decode(encoded.as_slice()).unwrap();
    let Some(wire::read_file_range_response::Result::Value(range)) = decoded.result else {
        panic!("real file range must return its value");
    };
    range
}
