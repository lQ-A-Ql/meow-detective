use app_services::evidence::EvidenceService;
use domain::{DataSource, DataSourceId, DataSourceKind, DataSourceProvenance};
use persistence_source::repositories::{
    datasource_repo::DataSourceRepo as SourceDataSourceRepo, file_repo::FileRepo,
};
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use prost::Message;
use std::sync::Arc;
use transport::preview::{image as image_codec, steg as steg_codec};
use transport::proto::meow::preview::{image::v1 as image, steg::v1 as steg};

#[test]
fn actual_image_session_encodes_original_reports_and_the_opened_binding() {
    let workspace =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.codex-tmp/preview-codec");
    std::fs::create_dir_all(&workspace).unwrap();
    let temporary = tempfile::tempdir_in(workspace).unwrap();
    let evidence = temporary.path().join("evidence");
    std::fs::create_dir(&evidence).unwrap();
    let mut original = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut original, 2, 3);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&[
                255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0, 255, 0, 255, 0, 255, 255,
            ])
            .unwrap();
        writer.finish().unwrap();
    }
    let path = evidence.join("sample.png");
    std::fs::write(&path, &original).unwrap();
    let active = app_services::case_service::create_case(
        &temporary.path().join("cases"),
        "Preview protocol",
        None,
    )
    .unwrap();
    let mut case_session = active.write_session().unwrap();
    let connection = &mut *case_session;
    let source = DataSource {
        id: DataSourceId("preview".into()),
        name: "evidence".into(),
        kind: DataSourceKind::LogicalDirectory,
        source_path: evidence,
        imported_at: chrono::Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    let mut storage =
        persistence_source::control::source_storage(&source.id.0, Some("windows"), None);
    storage.import_state = "ready".into();
    DataSourceRepo::new(connection)
        .insert_with_storage(&active.meta.id, &source, &storage)
        .unwrap();
    let mut control =
        persistence_source::SourceWriteSession::open_or_create(&active.case_root, &source.id)
            .unwrap();
    SourceDataSourceRepo::new(&control)
        .upsert_source_local_metadata(&active.meta.id, &source)
        .unwrap();
    let filesystem = evidence_core::LogicalFsReader::open(&source.source_path, "evidence").unwrap();
    evidence_access::file_service::enumerate_filesystem(&control, &source.id, &filesystem).unwrap();
    crate::tests::source_fixture::seal_source(connection, &mut control, &source.id).unwrap();
    let entry = FileRepo::new(&control)
        .find_by_data_source(&source.id)
        .unwrap()
        .into_iter()
        .find(|entry| entry.name == "sample.png")
        .unwrap();
    let global = persistence_source::control::GlobalFileId::new(source.id, entry.id).encode();
    let reference = evidence_access::file_service::get_file_metadata_for_case(
        connection,
        &active.case_root,
        &active.meta.id,
        &global.0,
    )
    .unwrap()
    .evidence_ref;
    let service = EvidenceService::new(
        Arc::default(),
        Arc::new(evidence_access::bitlocker_runtime::BitLockerUnlockRegistry::default()),
    );
    let opened = service
        .open(
            connection,
            &active.case_root,
            &active.meta.id,
            &reference,
            None,
        )
        .unwrap();
    let metadata = service
        .image_metadata_preview(
            connection,
            &active.case_root,
            &active.meta.id,
            &opened.info.handle_id,
        )
        .unwrap();
    let response =
        image::ImageMetadataResponse::decode(image_codec::response(Ok(metadata)).as_slice())
            .unwrap();
    let Some(image::image_metadata_response::Result::Value(metadata)) = response.result else {
        panic!("actual metadata report");
    };
    assert_eq!((metadata.width, metadata.height), (Some(2), Some(3)));
    assert_eq!(metadata.format.as_deref(), Some("png"));
    assert_eq!(metadata.status, image::MetadataStatus::Absent as i32);
    assert!(metadata.structure.as_ref().unwrap().segment_count >= 3);
    assert_eq!(
        transport::binding::from_proto(metadata.binding.as_ref().unwrap()).unwrap(),
        opened.binding,
    );
    let report = service
        .image_steg_preview(
            connection,
            &active.case_root,
            &active.meta.id,
            &opened.info.handle_id,
        )
        .unwrap();
    let response =
        steg::ImageStegResponse::decode(steg_codec::response(Ok(report)).as_slice()).unwrap();
    let Some(steg::image_steg_response::Result::Value(report)) = response.result else {
        panic!("actual statistical report");
    };
    assert_eq!(report.status, steg::Status::Completed as i32);
    assert_eq!(report.format.as_deref(), Some("png"));
    assert_eq!(report.planes.len(), 3);
    assert!(report.planes.iter().all(|plane| plane.samples == 6));
    assert_eq!(
        transport::binding::from_proto(report.binding.as_ref().unwrap()).unwrap(),
        opened.binding,
    );
    assert_eq!(std::fs::read(path).unwrap(), original);
    service
        .close(&active.meta.id, &opened.info.handle_id)
        .unwrap();
}
