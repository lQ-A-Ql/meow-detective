use super::{call, server};
use crate::state::AppState;
use domain::{DataSource, DataSourceId, DataSourceKind, DataSourceProvenance};
use evidence_access::file_service;
use persistence_source::control::{self as source_db, GlobalFileId};
use persistence_source::repositories::file_repo::FileRepo;
use persistence_sqlite::repositories::datasource_repo::{DataSourceRepo, DataSourceStorage};
use serde_json::json;
use transport::proto::meow::preview::steg::v1::{ImageSteg, Status};

fn attach_images(state: &AppState, directory: &std::path::Path) -> Vec<(String, String)> {
    let evidence = directory.join("evidence");
    std::fs::create_dir(&evidence).unwrap();
    let mut encoder = image_inspection::png_codec::Encoder::new(
        std::fs::File::create(evidence.join("red.png")).unwrap(),
        1,
        1,
    );
    encoder.set_color(image_inspection::png_codec::ColorType::Rgb);
    encoder.set_depth(image_inspection::png_codec::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&[255, 0, 0]).unwrap();
    writer.finish().unwrap();
    let binary = (0..130_001)
        .map(|index| (index % 256) as u8)
        .collect::<Vec<_>>();
    assert_eq!(binary.len(), 130_001);
    std::fs::write(evidence.join("binary.bin"), binary).unwrap();
    std::fs::write(evidence.join("text.txt"), "证据内容\nHello MCP\n").unwrap();
    let case = app_services::case_service::create_case(
        &directory.join("cases"),
        "MCP image inspection",
        None,
    )
    .unwrap();
    let source = DataSource {
        id: DataSourceId("mcp-images".into()),
        name: "evidence".into(),
        kind: DataSourceKind::LogicalDirectory,
        source_path: evidence,
        imported_at: chrono::Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    let mut storage = DataSourceStorage::source_db(&source.id.0, Some("windows"), None);
    storage.import_state = "ready".into();
    DataSourceRepo::new(&case.connection().unwrap())
        .insert_with_storage(&case.meta.id, &source, &storage)
        .unwrap();
    let connection = source_db::open_source_db(&case.case_root, &source.id).unwrap();
    DataSourceRepo::new(&connection)
        .upsert_source_local_metadata(&case.meta.id, &source)
        .unwrap();
    let filesystem = evidence_core::LogicalFsReader::open(&source.source_path, "evidence").unwrap();
    file_service::enumerate_filesystem(&connection, &source.id, &filesystem).unwrap();
    crate::tests::source_fixture::seal_source(&connection, &source.id).unwrap();
    let ids = FileRepo::new(&connection)
        .find_by_data_source(&source.id)
        .unwrap()
        .into_iter()
        .map(|entry| {
            (
                entry.name,
                GlobalFileId::new(source.id.clone(), entry.id).encode().0,
            )
        })
        .collect();
    state.set_test_case(Some(case));
    ids
}

#[tokio::test]
async fn http_image_inspection_preserves_protojson_and_actual_evidence_bytes() {
    let (state, endpoint, temporary) = server().await;
    let files = attach_images(&state, temporary.path());
    let file_id = |name: &str| &files.iter().find(|(file, _)| file == name).unwrap().1;
    let evidence = temporary.path().join("evidence");
    let original = std::fs::read(evidence.join("red.png")).unwrap();
    let response = call(
        &endpoint,
        "forensics.analyze_image_steg",
        json!({"fileId":file_id("red.png")}),
    )
    .await;
    assert_eq!(response["isError"], false);
    let report = &response["structuredContent"];
    let decoded: ImageSteg =
        transport::proto_json::from_value("meow.preview.steg.v1.ImageSteg", report.clone())
            .unwrap();
    assert_eq!(decoded.status, Status::Completed as i32);
    assert_eq!(report["status"], "STATUS_COMPLETED");
    assert_eq!(report["format"], "png");
    assert_eq!(
        (report["width"].as_u64(), report["height"].as_u64()),
        (Some(1), Some(1))
    );
    assert_eq!(report["blocksTotal"], 1);
    assert_eq!(decoded.blocks_scored, 0);
    assert!(decoded.binding.is_none());
    assert!(report.get("blocksScored").is_none());
    assert!(report.get("global").is_none());
    assert_eq!(report["planes"].as_array().unwrap().len(), 3);
    assert_eq!(report["planes"][0]["plane"], "r");
    assert_eq!(decoded.planes[0].samples, 1);
    assert_eq!(report["planes"][0]["samples"], "1");
    assert!(report["planes"][0].get("assessment").is_none());
    assert!(report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|warning| warning["code"] == "image.steg.small-image"));
    assert_eq!(std::fs::read(evidence.join("red.png")).unwrap(), original);
    for name in ["binary.bin", "text.txt"] {
        let original = std::fs::read(evidence.join(name)).unwrap();
        let response = call(
            &endpoint,
            "forensics.analyze_image_steg",
            json!({"fileId":file_id(name)}),
        )
        .await;
        assert_eq!(response["isError"], false);
        let report = &response["structuredContent"];
        let decoded: ImageSteg =
            transport::proto_json::from_value("meow.preview.steg.v1.ImageSteg", report.clone())
                .unwrap();
        assert_eq!(decoded.status, Status::Unsupported as i32);
        assert_eq!(report["status"], "STATUS_UNSUPPORTED");
        assert_eq!(report["reason"], "image.format");
        assert!(report.get("format").is_none());
        assert!(report.get("planes").is_none());
        assert_eq!(std::fs::read(evidence.join(name)).unwrap(), original);
    }
    state.mcp_host().shutdown();
}
