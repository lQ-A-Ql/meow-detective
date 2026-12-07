use domain::evidence_io::{BoundFilePreview, ImagePreview};
use image_inspection::{
    ExifBlockReport, ExifFields, ImageAnalysisReport, ImageAnalysisStatus, ImageFinding,
    ImageFormat, ImageIssueSeverity, ImageSegmentReport, ImageStructureHashes,
    ImageStructureReport, ImageWarning,
};
use prost::Message;
use transport::proto::meow::preview::{content::v1 as content, image::v1 as image};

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
        value: ImageAnalysisReport {
            status: ImageAnalysisStatus::Present,
            format: Some(ImageFormat::Png),
            dimensions: Some((1, 1)),
            exif: ExifFields {
                orientation: Some(6),
                make: Some("camera-make".into()),
                model: Some("camera-model".into()),
                software: Some("editor".into()),
                date_time_original: Some("2026:12:08 01:02:03".into()),
                create_date: Some("2026:12:08 01:02:04".into()),
                modify_date: Some("2026:12:08 01:02:05".into()),
                lens_model: Some("lens".into()),
                latitude: Some(31.5),
                longitude: Some(121.5),
                altitude: Some(-1.5),
                gps_date_time: Some("2026:12:08 01:02:06".into()),
            },
            warnings: vec![ImageWarning {
                code: "metadata",
                severity: ImageIssueSeverity::Warning,
                message: "warning",
                offset: Some(u64::MAX),
            }],
            exif_blocks: vec![ExifBlockReport {
                source: "png.eXIf",
                offset: 9_007_199_254_740_993,
                length: u64::MAX,
                decoded: true,
                field_count: 12,
                warnings: Vec::new(),
            }],
            structure: Some(ImageStructureReport {
                declared_end: Some(u64::MAX),
                trailing_bytes: Some(9_007_199_254_740_993),
                truncated: true,
                segments: vec![ImageSegmentReport {
                    kind: "IEND".into(),
                    offset: 9_007_199_254_740_993,
                    length: 12,
                    detail: Some("end".into()),
                }],
                segment_count: 2,
                segments_truncated: true,
                findings: vec![ImageFinding {
                    code: "image.truncated",
                    severity: ImageIssueSeverity::Error,
                    offset: Some(u64::MAX),
                    detail: Some("incomplete structure".into()),
                }],
                hashes: ImageStructureHashes {
                    whole_file_sha256: Some("a".repeat(64)),
                    trailing_sha256: Some("b".repeat(64)),
                    trailing_hashed_bytes: Some(9_007_199_254_740_993),
                },
            }),
            bytes_read: 1024,
        },
        binding: binding(),
    }));
    let response = image::ImageMetadataResponse::decode(bytes.as_slice()).unwrap();
    let Some(image::image_metadata_response::Result::Value(value)) = response.result else {
        panic!("metadata must return its value");
    };
    assert_eq!(value.warnings[0].offset, Some(u64::MAX));
    assert_eq!(value.format.as_deref(), Some("png"));
    assert_eq!((value.width, value.height), (Some(1), Some(1)));
    assert_eq!(value.orientation, Some(6));
    assert_eq!(value.make.as_deref(), Some("camera-make"));
    assert_eq!(value.model.as_deref(), Some("camera-model"));
    assert_eq!(value.software.as_deref(), Some("editor"));
    assert_eq!(
        value.date_time_original.as_deref(),
        Some("2026:12:08 01:02:03")
    );
    assert_eq!(value.create_date.as_deref(), Some("2026:12:08 01:02:04"));
    assert_eq!(value.modify_date.as_deref(), Some("2026:12:08 01:02:05"));
    assert_eq!(value.lens_model.as_deref(), Some("lens"));
    assert_eq!(
        (value.latitude, value.longitude, value.altitude),
        (Some(31.5), Some(121.5), Some(-1.5))
    );
    assert_eq!(value.gps_date_time.as_deref(), Some("2026:12:08 01:02:06"));
    assert_eq!(value.exif_blocks[0].offset, 9_007_199_254_740_993);
    assert_eq!(value.exif_blocks[0].length, u64::MAX);
    let structure = value.structure.unwrap();
    assert_eq!(structure.declared_end, Some(u64::MAX));
    assert_eq!(structure.trailing_bytes, Some(9_007_199_254_740_993));
    assert!(structure.truncated);
    assert!(structure.segments_truncated);
    assert_eq!(structure.segment_count, 2);
    assert_eq!(structure.segments[0].offset, 9_007_199_254_740_993);
    assert_eq!(
        structure.findings[0].severity,
        image::IssueSeverity::Error as i32
    );
    let hashes = structure.hashes.unwrap();
    assert_eq!(
        hashes.whole_file_sha256.as_deref(),
        Some("a".repeat(64).as_str())
    );
    assert_eq!(
        hashes.trailing_sha256.as_deref(),
        Some("b".repeat(64).as_str())
    );
    assert_eq!(hashes.trailing_hashed_bytes, Some(9_007_199_254_740_993));
    assert_eq!(
        transport::binding::from_proto(value.binding.as_ref().unwrap()).unwrap(),
        binding(),
    );
    let bytes =
        transport::preview::image::response(Err(transport::CommandError::invalid_input("expired")));
    let response = image::ImageMetadataResponse::decode(bytes.as_slice()).unwrap();
    assert!(matches!(
        response.result,
        Some(image::image_metadata_response::Result::Error(_))
    ));
}

#[test]
fn ntfs_parser_report_preserves_record_bytes_signed_runs_and_source_binding() {
    use fs_ntfs::{
        ForensicDataRun, NtfsRecordSourceRange, NtfsTechnicalAttribute, NtfsTechnicalFile,
    };
    use transport::proto::meow::preview::ntfs::v1 as ntfs;
    let record_raw = (0..=255).collect::<Vec<u8>>();
    let record_decoded = record_raw.iter().rev().copied().collect::<Vec<_>>();
    let expected = binding();
    let bytes = transport::preview::ntfs::response(Ok(BoundFilePreview {
        value: NtfsTechnicalFile {
            inode: u64::MAX,
            sequence_number: u16::MAX,
            flags: 3,
            parent_reference: Some(9_007_199_254_740_993),
            record_offset: 9_007_199_254_740_993,
            record_size: 1024,
            record_raw: record_raw.clone(),
            record_decoded: record_decoded.clone(),
            source_ranges: vec![NtfsRecordSourceRange {
                record_offset: 128,
                source_offset: u64::MAX,
                length: 512,
            }],
            attributes: vec![NtfsTechnicalAttribute {
                record_offset: 32,
                attribute_type: 0x80,
                name: Some("stream".into()),
                instance: u16::MAX,
                non_resident: true,
                allocated_size: Some(u64::MAX),
                real_size: Some(9_007_199_254_740_993),
                initialized_size: None,
                raw: vec![0, 255],
                data_runs: vec![ForensicDataRun {
                    header: 0xff,
                    length_field_size: 8,
                    offset_field_size: 8,
                    cluster_count: u64::MAX,
                    relative_lcn: Some(i64::MIN),
                    absolute_lcn: Some(i64::MAX),
                    logical_offset: 9_007_199_254_740_993,
                    raw: vec![255, 0, 1],
                    physical_offset: Some(u64::MAX),
                }],
            }],
        },
        binding: expected.clone(),
    }));
    let response = ntfs::TechnicalFileResponse::decode(bytes.as_slice()).unwrap();
    let Some(ntfs::technical_file_response::Result::Value(value)) = response.result else {
        panic!("NTFS parser report must return its value");
    };
    assert_eq!(value.inode, u64::MAX);
    assert_eq!(value.sequence_number, u32::from(u16::MAX));
    assert_eq!(value.parent_reference, Some(9_007_199_254_740_993));
    assert_eq!(value.record_offset, 9_007_199_254_740_993);
    assert_eq!(value.record_raw, record_raw);
    assert_eq!(value.record_decoded, record_decoded);
    assert_eq!(value.source_ranges[0].source_offset, u64::MAX);
    let attribute = &value.attributes[0];
    assert_eq!(attribute.instance, u32::from(u16::MAX));
    assert_eq!(attribute.allocated_size, Some(u64::MAX));
    assert_eq!(attribute.real_size, Some(9_007_199_254_740_993));
    assert_eq!(attribute.initialized_size, None);
    assert_eq!(attribute.raw, [0, 255]);
    let run = &attribute.data_runs[0];
    assert_eq!(run.cluster_count, u64::MAX);
    assert_eq!(run.relative_lcn, Some(i64::MIN));
    assert_eq!(run.absolute_lcn, Some(i64::MAX));
    assert_eq!(run.logical_offset, 9_007_199_254_740_993);
    assert_eq!(run.physical_offset, Some(u64::MAX));
    assert_eq!(run.raw, [255, 0, 1]);
    assert_eq!(
        transport::binding::from_proto(value.binding.as_ref().unwrap()).unwrap(),
        expected,
    );
}

#[test]
fn steg_inspection_report_preserves_statistics_planes_warnings_and_binding() {
    use image_inspection::{
        PlaneKind, StegAssessment, StegBand, StegBlockReport, StegFormat, StegMethod,
        StegMethodReport, StegPlaneReport, StegReport, StegSeverity, StegStatus, StegWarning,
    };
    use transport::proto::meow::preview::steg::v1 as steg;
    let expected = binding();
    let assessment = StegAssessment {
        score: Some(90.5),
        band: StegBand::High,
        methods_used: 3,
        methods: [StegMethod::ChiSquare, StegMethod::Rs, StegMethod::Spa]
            .into_iter()
            .map(|method| StegMethodReport {
                method,
                estimate: Some(0.25),
                score: Some(90.5),
                samples: u64::MAX,
            })
            .collect(),
    };
    let bytes = transport::preview::steg::response(Ok(BoundFilePreview {
        value: StegReport {
            status: StegStatus::Completed,
            format: Some(StegFormat::Png),
            width: Some(128),
            height: Some(64),
            planes: vec![StegPlaneReport {
                plane: PlaneKind::Red,
                samples: 9_007_199_254_740_993,
                unique_values: 256,
                assessment: Some(assessment),
            }],
            global: None,
            dominant_plane: Some(PlaneKind::Red),
            blocks: vec![StegBlockReport {
                x: 32,
                y: 16,
                width: 16,
                height: 16,
                plane: PlaneKind::Red,
                score: 75.5,
                band: StegBand::Medium,
                methods_used: 2,
            }],
            blocks_scored: 1,
            blocks_total: 32,
            warnings: vec![StegWarning {
                code: "image.steg.note",
                severity: StegSeverity::Info,
                message: "inspection note".into(),
            }],
            reason: None,
        },
        binding: expected.clone(),
    }));
    let response = steg::ImageStegResponse::decode(bytes.as_slice()).unwrap();
    let Some(steg::image_steg_response::Result::Value(value)) = response.result else {
        panic!("Steg inspection report must return its value");
    };
    assert_eq!(value.status, steg::Status::Completed as i32);
    assert_eq!(value.format.as_deref(), Some("png"));
    assert_eq!(value.dominant_plane.as_deref(), Some("r"));
    assert_eq!(value.planes[0].samples, 9_007_199_254_740_993);
    assert_eq!(value.planes[0].plane, "r");
    let assessment = value.planes[0].assessment.as_ref().unwrap();
    assert_eq!(assessment.score, Some(90.5));
    assert_eq!(assessment.band, steg::Band::High as i32);
    assert_eq!(assessment.methods_used, 3);
    assert_eq!(assessment.methods[0].samples, u64::MAX);
    assert_eq!(
        assessment
            .methods
            .iter()
            .map(|method| method.method)
            .collect::<Vec<_>>(),
        [
            steg::MethodKind::ChiSquare,
            steg::MethodKind::Rs,
            steg::MethodKind::Spa
        ]
        .map(|method| method as i32),
    );
    assert_eq!(value.blocks[0].score, 75.5);
    assert_eq!(value.blocks[0].band, steg::Band::Medium as i32);
    assert_eq!(value.warnings[0].code, "image.steg.note");
    assert_eq!(
        value.warnings[0].severity,
        image::IssueSeverity::Info as i32
    );
    assert_eq!(
        transport::binding::from_proto(value.binding.as_ref().unwrap()).unwrap(),
        expected,
    );
}

#[test]
fn preview_failures_preserve_original_inspection_status_and_reason() {
    use image_inspection::{StegFormat, StegReport, StegStatus};
    use transport::proto::meow::preview::steg::v1 as steg;
    for (status, reason, expected) in [
        (
            StegStatus::Unsupported,
            "image.format",
            steg::Status::Unsupported,
        ),
        (
            StegStatus::Oversized,
            "limit.bytes",
            steg::Status::Oversized,
        ),
        (
            StegStatus::Corrupt,
            "image.truncated",
            steg::Status::Corrupt,
        ),
    ] {
        let value = transport::preview::steg::report(StegReport::failed(
            status,
            Some(StegFormat::Bmp),
            Some((2, 3)),
            reason,
        ));
        assert_eq!(value.status, expected as i32);
        assert_eq!(value.reason.as_deref(), Some(reason));
        assert_eq!(value.format.as_deref(), Some("bmp"));
        assert_eq!((value.width, value.height), (Some(2), Some(3)));
        assert!(value.planes.is_empty());
        assert!(value.blocks.is_empty());
    }
    for (status, expected) in [
        (ImageAnalysisStatus::Absent, image::MetadataStatus::Absent),
        (
            ImageAnalysisStatus::Unsupported,
            image::MetadataStatus::Unsupported,
        ),
        (ImageAnalysisStatus::Corrupt, image::MetadataStatus::Corrupt),
        (
            ImageAnalysisStatus::Oversized,
            image::MetadataStatus::Oversized,
        ),
    ] {
        let bytes = transport::preview::image::response(Ok(BoundFilePreview {
            value: ImageAnalysisReport::empty(status),
            binding: binding(),
        }));
        let response = image::ImageMetadataResponse::decode(bytes.as_slice()).unwrap();
        let Some(image::image_metadata_response::Result::Value(value)) = response.result else {
            panic!("inspection status must return its value");
        };
        assert_eq!(value.status, expected as i32);
        assert!(value.structure.is_none());
        assert!(value.exif_blocks.is_empty());
    }
}
