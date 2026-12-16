#[path = "support/evidence_case.rs"]
mod fixture;

use app_services::evidence::EvidenceService;
use domain::image_inspection::{ImageAnalysisStatus, ImageFormat, StegFormat, StegStatus};
use domain::{DataSourceKind, FileEntryId};
use std::sync::Arc;

fn png() -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, 2, 3);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[
                255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0, 255, 0, 255, 0, 255, 255,
            ])
            .unwrap();
    }
    bytes
}

fn service() -> EvidenceService {
    EvidenceService::new(
        Arc::new(app_services::evidence::PreviewRuntimeRegistry::default()),
        Arc::new(evidence_access::bitlocker_runtime::BitLockerUnlockRegistry::default()),
    )
}

#[test]
fn real_image_session_returns_original_reports_and_preserves_the_opened_binding() {
    let case = fixture::EvidenceCase::new();
    let path = case.temp.path().join("evidence");
    std::fs::create_dir(&path).unwrap();
    let bytes = png();
    std::fs::write(path.join("sample.png"), &bytes).unwrap();
    let service = service();
    case.active
        .with_write(|connection| {
            let source = case.building_source(
                connection,
                "source",
                &path,
                DataSourceKind::LogicalDirectory,
            );
            fixture::entry(&source, "source", "image", "sample.png", bytes.len() as u64);
            let global = persistence_source::control::GlobalFileId::new(
                domain::DataSourceId("source".into()),
                FileEntryId("image".into()),
            )
            .encode()
            .0;
            let handle = service
                .open(
                    connection,
                    &case.active.case_root,
                    &case.active.meta.id,
                    &case.file_reference(connection, &global),
                    None,
                )
                .unwrap();
            let metadata = service
                .image_metadata_preview(
                    connection,
                    &case.active.case_root,
                    &case.active.meta.id,
                    &handle.info.handle_id,
                )
                .unwrap();
            assert_eq!(metadata.binding, handle.binding);
            assert_eq!(metadata.value.format, Some(ImageFormat::Png));
            assert_eq!(metadata.value.dimensions, Some((2, 3)));
            assert_eq!(metadata.value.status, ImageAnalysisStatus::Absent);
            assert!(metadata.value.bytes_read > 0);
            assert!(metadata.value.structure.as_ref().unwrap().segment_count >= 3);
            let report = service
                .image_steg_preview(
                    connection,
                    &case.active.case_root,
                    &case.active.meta.id,
                    &handle.info.handle_id,
                )
                .unwrap();
            assert_eq!(report.binding, handle.binding);
            assert_eq!(report.value.status, StegStatus::Completed);
            assert_eq!(report.value.format, Some(StegFormat::Png));
            assert_eq!(report.value.planes.len(), 3);
            assert!(report.value.planes.iter().all(|plane| plane.samples == 6));
            assert_eq!(std::fs::read(path.join("sample.png")).unwrap(), bytes);
            service
                .close(&case.active.meta.id, &handle.info.handle_id)
                .unwrap();
            assert!(service
                .image_metadata_preview(
                    connection,
                    &case.active.case_root,
                    &case.active.meta.id,
                    &handle.info.handle_id,
                )
                .is_err());
            Ok::<_, persistence_sqlite::DbError>(())
        })
        .unwrap();
}

#[test]
fn nonimage_session_preserves_the_original_unsupported_report_without_touching_evidence() {
    let case = fixture::EvidenceCase::new();
    let path = case.temp.path().join("evidence");
    std::fs::create_dir(&path).unwrap();
    let bytes = b"original evidence text";
    std::fs::write(path.join("note.txt"), bytes).unwrap();
    let service = service();
    case.active
        .with_write(|connection| {
            let source = case.building_source(
                connection,
                "source",
                &path,
                DataSourceKind::LogicalDirectory,
            );
            fixture::entry(&source, "source", "text", "note.txt", bytes.len() as u64);
            let global = persistence_source::control::GlobalFileId::new(
                domain::DataSourceId("source".into()),
                FileEntryId("text".into()),
            )
            .encode()
            .0;
            let opened = service
                .open(
                    connection,
                    &case.active.case_root,
                    &case.active.meta.id,
                    &case.file_reference(connection, &global),
                    None,
                )
                .unwrap();
            let report = service
                .image_steg_preview(
                    connection,
                    &case.active.case_root,
                    &case.active.meta.id,
                    &opened.info.handle_id,
                )
                .unwrap();
            assert_eq!(report.binding, opened.binding);
            assert_eq!(report.value.status, StegStatus::Unsupported);
            assert_eq!(report.value.reason, Some("image.format"));
            assert!(report.value.format.is_none());
            assert!(report.value.planes.is_empty());
            assert_eq!(std::fs::read(path.join("note.txt")).unwrap(), bytes);
            service
                .close(&case.active.meta.id, &opened.info.handle_id)
                .unwrap();
            Ok::<_, persistence_sqlite::DbError>(())
        })
        .unwrap();
}
