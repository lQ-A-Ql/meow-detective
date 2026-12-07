#[path = "support/evidence_case.rs"]
mod fixture;

use app_services::evidence::EvidenceService;
use domain::{DataSourceKind, FileEntryId};
use image_inspection::{ImageAnalysisStatus, ImageFormat, StegFormat, StegStatus};
use prost::Message;
use std::sync::Arc;
use transport::proto::meow::preview::{image::v1 as image, steg::v1 as steg};

fn png() -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut encoder = image_inspection::png_codec::Encoder::new(&mut bytes, 2, 3);
        encoder.set_color(image_inspection::png_codec::ColorType::Rgb);
        encoder.set_depth(image_inspection::png_codec::BitDepth::Eight);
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
        Arc::new(app_services::bitlocker_runtime::BitLockerUnlockRegistry::default()),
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
        .with_conn(|connection| {
            let source = case.source(
                connection,
                "source",
                &path,
                DataSourceKind::LogicalDirectory,
            );
            fixture::entry(&source, "source", "image", "sample.png", bytes.len() as u64);
            let global = source_kernel::source_db::GlobalFileId::new(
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
            let encoded = transport::preview::image::response(Ok(metadata));
            let response = image::ImageMetadataResponse::decode(encoded.as_slice()).unwrap();
            let Some(image::image_metadata_response::Result::Value(metadata)) = response.result
            else {
                panic!("image metadata response");
            };
            assert_eq!((metadata.width, metadata.height), (Some(2), Some(3)));
            assert_eq!(
                transport::binding::from_proto(metadata.binding.as_ref().unwrap()).unwrap(),
                handle.binding,
            );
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
            let encoded = transport::preview::steg::response(Ok(report));
            let response = steg::ImageStegResponse::decode(encoded.as_slice()).unwrap();
            let Some(steg::image_steg_response::Result::Value(report)) = response.result else {
                panic!("image statistical response");
            };
            assert_eq!(report.planes[0].samples, 6);
            assert_eq!(
                transport::binding::from_proto(report.binding.as_ref().unwrap()).unwrap(),
                handle.binding,
            );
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
            Ok(())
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
        .with_conn(|connection| {
            let source = case.source(
                connection,
                "source",
                &path,
                DataSourceKind::LogicalDirectory,
            );
            fixture::entry(&source, "source", "text", "note.txt", bytes.len() as u64);
            let global = source_kernel::source_db::GlobalFileId::new(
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
            Ok(())
        })
        .unwrap();
}
