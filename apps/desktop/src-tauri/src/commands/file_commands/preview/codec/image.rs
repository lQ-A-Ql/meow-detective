use domain::evidence_io::BoundFilePreview;
use image_inspection::{
    ExifBlockReport, ImageAnalysisReport, ImageAnalysisStatus, ImageFinding, ImageIssueSeverity,
    ImageSegmentReport, ImageStructureHashes, ImageStructureReport, ImageWarning,
};
use prost::Message;

use transport::{proto::meow::preview::image::v1 as wire, CommandError};

pub(crate) fn response(
    result: Result<BoundFilePreview<ImageAnalysisReport>, CommandError>,
) -> Vec<u8> {
    use wire::image_metadata_response::Result;
    wire::ImageMetadataResponse {
        result: Some(
            match result.and_then(|value| {
                let report = value.value;
                let (width, height) = report
                    .dimensions
                    .map_or((None, None), |(width, height)| (Some(width), Some(height)));
                Ok(wire::ImageMetadata {
                    status: match report.status {
                        ImageAnalysisStatus::Present => wire::MetadataStatus::Present,
                        ImageAnalysisStatus::Absent => wire::MetadataStatus::Absent,
                        ImageAnalysisStatus::Unsupported => wire::MetadataStatus::Unsupported,
                        ImageAnalysisStatus::Corrupt => wire::MetadataStatus::Corrupt,
                        ImageAnalysisStatus::Oversized => wire::MetadataStatus::Oversized,
                    } as i32,
                    format: report.format.map(|format| format.as_str().into()),
                    width,
                    height,
                    orientation: report.exif.orientation.map(Into::into),
                    make: report.exif.make,
                    model: report.exif.model,
                    software: report.exif.software,
                    date_time_original: report.exif.date_time_original,
                    create_date: report.exif.create_date,
                    modify_date: report.exif.modify_date,
                    lens_model: report.exif.lens_model,
                    latitude: report.exif.latitude,
                    longitude: report.exif.longitude,
                    altitude: report.exif.altitude,
                    gps_date_time: report.exif.gps_date_time,
                    warnings: report.warnings.into_iter().map(warning).collect(),
                    exif_blocks: report.exif_blocks.into_iter().map(block).collect(),
                    structure: report.structure.map(structure),
                    binding: Some(
                        transport::binding::to_proto(&value.binding)
                            .map_err(|_| CommandError::internal("Invalid image preview binding"))?,
                    ),
                })
            }) {
                Ok(value) => Result::Value(Box::new(value)),
                Err(error) => Result::Error(transport::rpc::error(error)),
            },
        ),
    }
    .encode_to_vec()
}

fn severity(value: ImageIssueSeverity) -> wire::IssueSeverity {
    match value {
        ImageIssueSeverity::Info => wire::IssueSeverity::Info,
        ImageIssueSeverity::Warning => wire::IssueSeverity::Warning,
        ImageIssueSeverity::Error => wire::IssueSeverity::Error,
    }
}

fn warning(value: ImageWarning) -> wire::MetadataWarning {
    wire::MetadataWarning {
        code: value.code.into(),
        severity: severity(value.severity) as i32,
        message: value.message.into(),
        offset: value.offset,
    }
}

fn block(value: ExifBlockReport) -> wire::ExifBlock {
    wire::ExifBlock {
        source: value.source.into(),
        offset: value.offset,
        length: value.length,
        decoded: value.decoded,
        field_count: value.field_count,
        warnings: value.warnings.into_iter().map(warning).collect(),
    }
}

fn structure(value: ImageStructureReport) -> wire::ImageStructure {
    wire::ImageStructure {
        declared_end: value.declared_end,
        trailing_bytes: value.trailing_bytes,
        truncated: value.truncated,
        segment_count: value.segment_count,
        segments: value.segments.into_iter().map(segment).collect(),
        segments_truncated: value.segments_truncated,
        findings: value.findings.into_iter().map(finding).collect(),
        hashes: Some(hashes(value.hashes)),
    }
}

fn segment(value: ImageSegmentReport) -> wire::Segment {
    wire::Segment {
        kind: value.kind,
        offset: value.offset,
        length: value.length,
        detail: value.detail,
    }
}

fn finding(value: ImageFinding) -> wire::StructureFinding {
    wire::StructureFinding {
        code: value.code.into(),
        severity: severity(value.severity) as i32,
        offset: value.offset,
        detail: value.detail,
    }
}

fn hashes(value: ImageStructureHashes) -> wire::StructureHashes {
    wire::StructureHashes {
        whole_file_sha256: value.whole_file_sha256,
        trailing_sha256: value.trailing_sha256,
        trailing_hashed_bytes: value.trailing_hashed_bytes,
    }
}
