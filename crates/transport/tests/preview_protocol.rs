use domain::evidence_io::{BoundFilePreview, ImagePreview};
use prost::Message;
use transport::proto::meow::preview::content::v1 as content;

#[test]
fn image_preview_stays_binary_and_preserves_the_actual_binding() {
    let source = domain::structure::SourceRevisionRef {
        case_id: "case".into(),
        source_id: "source".into(),
        revision: u64::MAX,
    };
    let expected = domain::structure::SourceBinding::new(
        domain::structure::SourceCaptureRef::new(
            source.clone(),
            domain::structure::AcquisitionId("capture".into()),
        )
        .unwrap(),
        "ab".repeat(32),
        "generation",
        vec![source],
    )
    .unwrap();
    let bytes = transport::preview::content::image_response(Ok(BoundFilePreview {
        value: ImagePreview {
            data: vec![0, 255, 10],
            mime_type: "image/png".into(),
            width: 1,
            height: 1,
            size: u64::MAX,
        },
        binding: expected.clone(),
    }));
    let response = content::ImagePreviewResponse::decode(bytes.as_slice()).unwrap();
    let Some(content::image_preview_response::Result::Value(value)) = response.result else {
        panic!("image preview must return its value");
    };
    assert_eq!(value.data, [0, 255, 10]);
    assert_eq!(value.size, u64::MAX);
    assert_eq!(
        transport::binding::from_proto(value.binding.as_ref().unwrap()).unwrap(),
        expected
    );
}
