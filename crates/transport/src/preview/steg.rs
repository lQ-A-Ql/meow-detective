use domain::evidence_io::BoundFilePreview;
use prost::Message;

use crate::{
    dto::{
        ImageStegAssessmentDto, ImageStegBandDto, ImageStegBlockDto, ImageStegDto,
        ImageStegMethodDto, ImageStegMethodKindDto, ImageStegPlaneDto, ImageStegStatusDto,
        ImageStegWarningDto,
    },
    proto::meow::preview::steg::v1 as wire,
    CommandError,
};

pub fn response(result: Result<BoundFilePreview<ImageStegDto>, CommandError>) -> Vec<u8> {
    use wire::image_steg_response::Result;
    wire::ImageStegResponse {
        result: Some(
            match result.and_then(|value| {
                Ok(wire::ImageSteg {
                    status: match value.value.status {
                        ImageStegStatusDto::Completed => wire::Status::Completed,
                        ImageStegStatusDto::Unsupported => wire::Status::Unsupported,
                        ImageStegStatusDto::Oversized => wire::Status::Oversized,
                        ImageStegStatusDto::Corrupt => wire::Status::Corrupt,
                    } as i32,
                    format: value.value.format,
                    width: value.value.width,
                    height: value.value.height,
                    reason: value.value.reason,
                    global: value.value.global.map(assessment),
                    dominant_plane: value.value.dominant_plane,
                    planes: value.value.planes.into_iter().map(plane).collect(),
                    blocks: value.value.blocks.into_iter().map(block).collect(),
                    blocks_scored: value.value.blocks_scored,
                    blocks_total: value.value.blocks_total,
                    warnings: value.value.warnings.into_iter().map(warning).collect(),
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

fn band(value: ImageStegBandDto) -> wire::Band {
    match value {
        ImageStegBandDto::Low => wire::Band::Low,
        ImageStegBandDto::Medium => wire::Band::Medium,
        ImageStegBandDto::High => wire::Band::High,
        ImageStegBandDto::Inconclusive => wire::Band::Inconclusive,
    }
}

fn assessment(value: ImageStegAssessmentDto) -> wire::Assessment {
    wire::Assessment {
        score: value.score,
        band: band(value.band) as i32,
        methods_used: value.methods_used.into(),
        methods: value.methods.into_iter().map(method).collect(),
    }
}

fn method(value: ImageStegMethodDto) -> wire::Method {
    wire::Method {
        method: match value.method {
            ImageStegMethodKindDto::ChiSquare => wire::MethodKind::ChiSquare,
            ImageStegMethodKindDto::Rs => wire::MethodKind::Rs,
            ImageStegMethodKindDto::Spa => wire::MethodKind::Spa,
        } as i32,
        estimate: value.estimate,
        score: value.score,
        samples: value.samples,
    }
}

fn plane(value: ImageStegPlaneDto) -> wire::Plane {
    wire::Plane {
        plane: value.plane,
        samples: value.samples,
        unique_values: value.unique_values,
        assessment: value.assessment.map(assessment),
    }
}

fn block(value: ImageStegBlockDto) -> wire::Block {
    wire::Block {
        x: value.x,
        y: value.y,
        width: value.width,
        height: value.height,
        plane: value.plane,
        score: value.score,
        band: band(value.band) as i32,
        methods_used: value.methods_used.into(),
    }
}

fn warning(value: ImageStegWarningDto) -> wire::Warning {
    wire::Warning {
        code: value.code,
        severity: super::image::severity(value.severity) as i32,
        message: value.message,
    }
}
