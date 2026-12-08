use prost::Message;
use transport::{
    analysis::requests::plugin_run,
    proto::meow::{analysis::v1 as wire, common::v1 as common},
};

fn request(revision: u64) -> wire::PluginRunRequest {
    wire::PluginRunRequest {
        capture: Some(common::SourceCaptureRef {
            source: Some(common::SourceRevisionRef {
                case_id: "case".into(),
                source_id: "source".into(),
                revision,
            }),
            acquisition_id: "acquisition".into(),
        }),
        client_request_key: "request".into(),
    }
}

#[test]
fn plugin_run_keeps_capture_and_request_identity_through_binary() {
    let value = request(u64::MAX);
    let decoded = wire::PluginRunRequest::decode(value.encode_to_vec().as_slice()).unwrap();
    let model = plugin_run(decoded).unwrap();
    assert_eq!(model.capture.source.case_id, "case");
    assert_eq!(model.capture.source.source_id, "source");
    assert_eq!(model.capture.source.revision, u64::MAX);
    assert_eq!(model.capture.acquisition_id.as_str(), "acquisition");
    assert_eq!(model.client_request_key, "request");
}

#[test]
fn plugin_run_rejects_missing_capture_and_request_identity() {
    let mut value = request(1);
    value.capture = None;
    assert!(plugin_run(value).is_err());
    let mut value = request(1);
    value.capture.as_mut().unwrap().source = None;
    assert!(plugin_run(value).is_err());
    let mut value = request(1);
    value.capture.as_mut().unwrap().acquisition_id.clear();
    assert!(plugin_run(value).is_err());
    let mut value = request(1);
    value.client_request_key.clear();
    assert!(plugin_run(value).is_err());
}
