use domain::evidence_io::{BoundFilePreview, ImagePreview};
use prost::Message;
use transport::{
    dto::{ImageIssueSeverityDto, ImageMetadataStatusDto},
    proto::meow::preview::{content::v1 as content, image::v1 as image},
};

fn binding() -> domain::structure::SourceBinding {
    let source = domain::structure::SourceRevisionRef {
        case_id: "case".into(),
        source_id: "source".into(),
        revision: u64::MAX,
    };
    domain::structure::SourceBinding::new(
        domain::structure::SourceCaptureRef::new(
            source.clone(),
            domain::structure::AcquisitionId("capture".into()),
        )
        .unwrap(),
        "ab".repeat(32),
        "generation",
        vec![source],
    )
    .unwrap()
}

#[test]
fn image_preview_stays_binary_and_preserves_the_actual_binding() {
    let expected = binding();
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

#[test]
fn image_metadata_preserves_offsets_and_converts_typed_errors() {
    let bytes = transport::preview::image::response(Ok(BoundFilePreview {
        value: transport::dto::ImageMetadataDto {
            status: ImageMetadataStatusDto::Present,
            format: Some("png".into()),
            width: Some(1),
            height: Some(1),
            orientation: None,
            make: None,
            model: None,
            software: None,
            date_time_original: None,
            create_date: None,
            modify_date: None,
            lens_model: None,
            latitude: None,
            longitude: None,
            altitude: None,
            gps_date_time: None,
            warnings: vec![transport::dto::ImageMetadataWarningDto {
                code: "metadata".into(),
                severity: ImageIssueSeverityDto::Warning,
                message: "warning".into(),
                offset: Some(u64::MAX),
            }],
            exif_blocks: Vec::new(),
            structure: None,
        },
        binding: binding(),
    }));
    let response = image::ImageMetadataResponse::decode(bytes.as_slice()).unwrap();
    let Some(image::image_metadata_response::Result::Value(value)) = response.result else {
        panic!("metadata must return its value");
    };
    assert_eq!(value.warnings[0].offset, Some(u64::MAX));
    let bytes =
        transport::preview::image::response(Err(transport::CommandError::invalid_input("expired")));
    let response = image::ImageMetadataResponse::decode(bytes.as_slice()).unwrap();
    assert!(matches!(
        response.result,
        Some(image::image_metadata_response::Result::Error(_))
    ));
}
