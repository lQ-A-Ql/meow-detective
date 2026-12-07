use domain::evidence_io::BoundFilePreview;
use prost::Message;

use crate::{
    dto::{
        ImageExifBlockDto, ImageIssueSeverityDto, ImageMetadataDto, ImageMetadataStatusDto,
        ImageMetadataWarningDto, ImageSegmentDto, ImageStructureDto, ImageStructureFindingDto,
        ImageStructureHashesDto,
    },
    proto::meow::preview::image::v1 as wire,
    CommandError,
};

pub fn response(result: Result<BoundFilePreview<ImageMetadataDto>, CommandError>) -> Vec<u8> {
    use wire::image_metadata_response::Result;
    wire::ImageMetadataResponse {
        result: Some(
            match result.and_then(|value| {
                Ok(wire::ImageMetadata {
                    status: match value.value.status {
                        ImageMetadataStatusDto::Present => wire::MetadataStatus::Present,
                        ImageMetadataStatusDto::Absent => wire::MetadataStatus::Absent,
                        ImageMetadataStatusDto::Unsupported => wire::MetadataStatus::Unsupported,
                        ImageMetadataStatusDto::Corrupt => wire::MetadataStatus::Corrupt,
                        ImageMetadataStatusDto::Oversized => wire::MetadataStatus::Oversized,
                    } as i32,
                    format: value.value.format,
                    width: value.value.width,
                    height: value.value.height,
                    orientation: value.value.orientation.map(Into::into),
                    make: value.value.make,
                    model: value.value.model,
                    software: value.value.software,
                    date_time_original: value.value.date_time_original,
                    create_date: value.value.create_date,
                    modify_date: value.value.modify_date,
                    lens_model: value.value.lens_model,
                    latitude: value.value.latitude,
                    longitude: value.value.longitude,
                    altitude: value.value.altitude,
                    gps_date_time: value.value.gps_date_time,
                    warnings: value.value.warnings.into_iter().map(warning).collect(),
                    exif_blocks: value.value.exif_blocks.into_iter().map(block).collect(),
                    structure: value.value.structure.map(structure),
                    binding: Some(
                        crate::binding::to_proto(&value.binding)
                            .map_err(CommandError::from_service_error)?,
                    ),
                })
            }) {
                Ok(value) => Result::Value(value),
                Err(error) => Result::Error(crate::rpc::error(error)),
            },
        ),
    }
    .encode_to_vec()
}

pub fn severity(value: ImageIssueSeverityDto) -> wire::IssueSeverity {
    match value {
        ImageIssueSeverityDto::Info => wire::IssueSeverity::Info,
        ImageIssueSeverityDto::Warning => wire::IssueSeverity::Warning,
        ImageIssueSeverityDto::Error => wire::IssueSeverity::Error,
    }
}

fn warning(value: ImageMetadataWarningDto) -> wire::MetadataWarning {
    wire::MetadataWarning {
        code: value.code,
        severity: severity(value.severity) as i32,
        message: value.message,
        offset: value.offset,
    }
}

fn block(value: ImageExifBlockDto) -> wire::ExifBlock {
    wire::ExifBlock {
        source: value.source,
        offset: value.offset,
        length: value.length,
        decoded: value.decoded,
        field_count: value.field_count,
        warnings: value.warnings.into_iter().map(warning).collect(),
    }
}

fn structure(value: ImageStructureDto) -> wire::ImageStructure {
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

fn segment(value: ImageSegmentDto) -> wire::Segment {
    wire::Segment {
        kind: value.kind,
        offset: value.offset,
        length: value.length,
        detail: value.detail,
    }
}

fn finding(value: ImageStructureFindingDto) -> wire::StructureFinding {
    wire::StructureFinding {
        code: value.code,
        severity: severity(value.severity) as i32,
        offset: value.offset,
        detail: value.detail,
    }
}

fn hashes(value: ImageStructureHashesDto) -> wire::StructureHashes {
    wire::StructureHashes {
        whole_file_sha256: value.whole_file_sha256,
        trailing_sha256: value.trailing_sha256,
        trailing_hashed_bytes: value.trailing_hashed_bytes,
    }
}
