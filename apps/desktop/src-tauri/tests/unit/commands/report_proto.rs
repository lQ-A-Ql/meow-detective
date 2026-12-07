use tauri::ipc::InvokeBody;
use transport::proto::meow::{capability::v1 as capability, report::v1 as report};

#[test]
fn report_and_capability_boundaries_reject_json_and_malformed_binary() {
    for body in [
        InvokeBody::Json(serde_json::json!({"caseId":"case"})),
        InvokeBody::Raw(vec![0xff, 0xff]),
    ] {
        assert!(
            crate::commands::protobuf::decode_body::<report::ExportReportRequest>(&body).is_err()
        );
        assert!(
            crate::commands::protobuf::decode_body::<capability::SourceCapabilityRequest>(&body)
                .is_err()
        );
    }
}

#[test]
fn report_and_capability_binary_boundaries_preserve_generated_values() {
    use prost::Message;

    let request = report::SaveReportRequest {
        case_id: "case".into(),
        report_id: "report".into(),
        destination: "exports/report.json".into(),
        overwrite: false,
    };
    let body = InvokeBody::Raw(request.encode_to_vec());
    let decoded =
        crate::commands::protobuf::decode_body::<report::SaveReportRequest>(&body).unwrap();
    assert!(!transport::report::save_request(decoded).unwrap().overwrite);
    let body = InvokeBody::Raw(
        capability::SourceCapabilityRequest {
            case_id: "case".into(),
            data_source_id: "source".into(),
            capability: capability::CapabilityKind::Timeline as i32,
        }
        .encode_to_vec(),
    );
    let decoded =
        crate::commands::protobuf::decode_body::<capability::SourceCapabilityRequest>(&body)
            .unwrap();
    assert_eq!(
        transport::capability::request(decoded).unwrap().2,
        domain::capability::CapabilityKind::Timeline
    );
}
