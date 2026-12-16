use super::{read_file_range_for_state, support, AppState};

fn preview(state: &AppState) -> app_services::evidence::EvidenceService {
    app_services::evidence::EvidenceService::new(
        state.preview_runtime().clone(),
        state.bitlocker_runtime().clone(),
    )
}

fn open(
    service: &app_services::evidence::EvidenceService,
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &std::path::Path,
    case_id: &str,
    file_id: &str,
) -> domain::evidence_io::OpenedFile {
    let reference = evidence_access::file_service::get_file_metadata_for_case(
        connection,
        case_root,
        &domain::CaseId(case_id.into()),
        file_id,
    )
    .unwrap()
    .evidence_ref;
    service
        .open(
            connection,
            case_root,
            &domain::CaseId(case_id.into()),
            &reference,
            None,
        )
        .unwrap()
}

#[test]
fn read_file_range_requires_active_case_instead_of_empty_hex_fallback() {
    let state = AppState::default();
    let request = domain::evidence_io::FileRangeRequest {
        handle_id: "file:any".to_string(),
        offset: 0,
        length: 16,
    };

    let error =
        read_file_range_for_state(&state, &request).expect_err("active case should be required");

    assert_eq!(error.code, "NO_ACTIVE_CASE");
    assert!(error.message.contains("No active case"));
}

#[test]
fn image_preview_logical_directory_reads_direct_without_service_fallback() {
    support::with_logical_case_file(
        "image-inline-logical",
        "tiny.png",
        support::PNG_BYTES,
        |connection, case_id, file_id, _, case_root| {
            let state = support::test_state_with_case(&case_id, case_root.clone());
            let service = preview(&state);
            let handle = open(&service, connection, &case_root, &case_id, &file_id);
            let image = service
                .image_preview(
                    connection,
                    &case_root,
                    &domain::CaseId(case_id.clone()),
                    &handle.info.handle_id,
                )
                .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?
                .value;

            assert_eq!(image.mime_type, "image/png");
            assert_eq!(image.data, support::PNG_BYTES);

            Ok(())
        },
    );
}

#[test]
fn image_preview_raw_image_reads_via_bytes_only_service_path() {
    support::with_raw_exfat_case_file(
        "image-raw-inline",
        "png",
        |connection, case_id, file_id, case_root| {
            let state = support::test_state_with_case(&case_id, case_root.clone());
            let service = preview(&state);
            let handle = open(&service, connection, &case_root, &case_id, &file_id);
            let image = service
                .image_preview(
                    connection,
                    &case_root,
                    &domain::CaseId(case_id.clone()),
                    &handle.info.handle_id,
                )
                .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?
                .value;

            assert_eq!(image.mime_type, "image/png");
            assert_eq!(image.data.len(), 1536);
            assert_eq!(&image.data[..support::PNG_BYTES.len()], support::PNG_BYTES);
            assert!(image.data[support::PNG_BYTES.len()..512]
                .iter()
                .all(|byte| *byte == b'A'));
            assert_eq!(&image.data[512..1024], vec![b'B'; 512].as_slice());
            assert_eq!(&image.data[1024..1536], vec![b'C'; 512].as_slice());

            Ok(())
        },
    );
}

#[test]
fn text_preview_raw_image_header_reads_via_bytes_only_service_path() {
    support::with_raw_exfat_case_file(
        "text-raw-header",
        "bin",
        |connection, case_id, file_id, case_root| {
            let state = support::test_state_with_case(&case_id, case_root.clone());
            let service = preview(&state);
            let handle = open(&service, connection, &case_root, &case_id, &file_id);
            let preview = service
                .text_preview(
                    connection,
                    &case_root,
                    &domain::CaseId(case_id.clone()),
                    &handle.info.handle_id,
                    Some(16),
                )
                .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?
                .value;

            assert_eq!(preview.content, "AAAAAAAAAAAAAAAA");
            assert_eq!(preview.encoding, "UTF-8");
            assert!(!preview.is_binary);
            assert!(preview.is_truncated);

            Ok(())
        },
    );
}
