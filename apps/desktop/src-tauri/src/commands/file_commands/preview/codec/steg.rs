use domain::evidence_io::BoundFilePreview;
use image_inspection::{
    StegAssessment, StegBand, StegBlockReport, StegMethod, StegMethodReport, StegPlaneReport,
    StegReport, StegSeverity, StegStatus, StegWarning,
};
use prost::Message;

use transport::{
    proto::meow::preview::{image::v1::IssueSeverity, steg::v1 as wire},
    CommandError,
};

pub(crate) fn response(result: Result<BoundFilePreview<StegReport>, CommandError>) -> Vec<u8> {
    use wire::image_steg_response::Result;
    wire::ImageStegResponse {
        result: Some(
            match result.and_then(|value| {
                let mut response = report(value.value);
                response.binding = Some(
                    transport::binding::to_proto(&value.binding)
                        .map_err(|_| CommandError::internal("Invalid image inspection binding"))?,
                );
                Ok(response)
            }) {
                Ok(value) => Result::Value(Box::new(value)),
                Err(error) => Result::Error(transport::rpc::error(error)),
            },
        ),
    }
    .encode_to_vec()
}

pub(crate) fn report(value: StegReport) -> wire::ImageSteg {
    wire::ImageSteg {
        status: match value.status {
            StegStatus::Completed => wire::Status::Completed,
            StegStatus::Unsupported => wire::Status::Unsupported,
            StegStatus::Oversized => wire::Status::Oversized,
            StegStatus::Corrupt => wire::Status::Corrupt,
        } as i32,
        format: value.format.map(|format| format.as_str().into()),
        width: value.width,
        height: value.height,
        reason: value.reason.map(Into::into),
        global: value.global.map(assessment),
        dominant_plane: value.dominant_plane.map(|plane| plane.as_str().into()),
        planes: value.planes.into_iter().map(plane).collect(),
        blocks: value.blocks.into_iter().map(block).collect(),
        blocks_scored: value.blocks_scored,
        blocks_total: value.blocks_total,
        warnings: value.warnings.into_iter().map(warning).collect(),
        binding: None,
    }
}

fn band(value: StegBand) -> wire::Band {
    match value {
        StegBand::Low => wire::Band::Low,
        StegBand::Medium => wire::Band::Medium,
        StegBand::High => wire::Band::High,
        StegBand::Inconclusive => wire::Band::Inconclusive,
    }
}

fn assessment(value: StegAssessment) -> wire::Assessment {
    wire::Assessment {
        score: value.score,
        band: band(value.band) as i32,
        methods_used: value.methods_used.into(),
        methods: value.methods.into_iter().map(method).collect(),
    }
}

fn method(value: StegMethodReport) -> wire::Method {
    wire::Method {
        method: match value.method {
            StegMethod::ChiSquare => wire::MethodKind::ChiSquare,
            StegMethod::Rs => wire::MethodKind::Rs,
            StegMethod::Spa => wire::MethodKind::Spa,
        } as i32,
        estimate: value.estimate,
        score: value.score,
        samples: value.samples,
    }
}

fn plane(value: StegPlaneReport) -> wire::Plane {
    wire::Plane {
        plane: value.plane.as_str().into(),
        samples: value.samples,
        unique_values: value.unique_values,
        assessment: value.assessment.map(assessment),
    }
}

fn block(value: StegBlockReport) -> wire::Block {
    wire::Block {
        x: value.x,
        y: value.y,
        width: value.width,
        height: value.height,
        plane: value.plane.as_str().into(),
        score: value.score,
        band: band(value.band) as i32,
        methods_used: value.methods_used.into(),
    }
}

fn warning(value: StegWarning) -> wire::Warning {
    wire::Warning {
        code: value.code.into(),
        severity: match value.severity {
            StegSeverity::Info => IssueSeverity::Info,
            StegSeverity::Warning => IssueSeverity::Warning,
        } as i32,
        message: value.message,
    }
}
