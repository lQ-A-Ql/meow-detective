use domain::analysis_query::{AnalysisParseStatusDto, AndroidDeviceFactDto, AndroidDeviceInfoDto};

#[test]
fn android_device_info_uses_camel_case_contract() {
    let dto = AndroidDeviceInfoDto {
        result: None,
        status: AnalysisParseStatusDto::Parsed,
        model: Some("Pixel Test".to_string()),
        manufacturer: None,
        android_version: Some("15".to_string()),
        sdk_int: Some("35".to_string()),
        build_id: None,
        build_fingerprint: None,
        serial_number: None,
        android_id: None,
        imei: None,
        facts: vec![AndroidDeviceFactDto {
            field: "model".to_string(),
            value: "Pixel Test".to_string(),
            confidence: "direct".to_string(),
            source_file_id: "file-1".to_string(),
            source_path: "/system/build.prop".to_string(),
            parser: "android.system-packages.v1".to_string(),
            warning: None,
        }],
        warnings: Vec::new(),
    };

    let value = serde_json::to_value(dto).expect("serializes");
    assert_eq!(value["androidVersion"], "15");
    assert_eq!(value["facts"][0]["sourceFileId"], "file-1");
}

#[test]
fn android_package_request_rejects_an_excessive_page_limit() {
    let request = transport::proto::meow::analysis::v1::SourcePageRequest {
        case_id: "case".into(),
        data_source_id: "source-1".to_string(),
        offset: 0,
        limit: u32::MAX,
        result: Some(transport::proto::meow::evidence::v1::ReceiptRef {
            kind: transport::proto::meow::evidence::v1::ReceiptKind::SnapshotAnalysis as i32,
            generation: Some(transport::proto::meow::evidence::v1::GenerationRef {
                source_revision: Some(transport::proto::meow::common::v1::SourceRevisionRef {
                    case_id: "case".into(),
                    source_id: "source-1".into(),
                    revision: 1,
                }),
                generation: "catalog".into(),
            }),
            id: "receipt-1".into(),
        }),
    };

    assert!(transport::analysis::requests::page(request).is_err());
}
