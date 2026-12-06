use domain::structure::{SourceBinding, SourceRevisionRef};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum BindingError {
    #[error("evidence binding is invalid: {0}")]
    Invalid(String),
}

pub fn to_proto(binding: &SourceBinding) -> crate::proto::meow::evidence::v1::EvidenceBinding {
    use crate::proto::meow::common::v1 as common;
    use crate::proto::meow::evidence::v1 as evidence;

    evidence::EvidenceBinding {
        capture: Some(common::SourceCaptureRef {
            source: Some(revision_to_proto(&binding.capture.source)),
            acquisition_id: binding.capture.acquisition_id.as_str().to_owned(),
        }),
        scope_fingerprint: hex::decode(&binding.scope_fingerprint)
            .expect("validated binding fingerprint is hexadecimal"),
        generation_identity: binding.generation_identity.clone(),
        dependencies: binding.dependencies.iter().map(revision_to_proto).collect(),
    }
}

pub fn from_proto(
    value: &crate::proto::meow::evidence::v1::EvidenceBinding,
) -> Result<SourceBinding, BindingError> {
    let capture = value
        .capture
        .as_ref()
        .ok_or_else(|| BindingError::Invalid("capture is missing".into()))?;
    let source = capture
        .source
        .as_ref()
        .ok_or_else(|| BindingError::Invalid("capture.source is missing".into()))?;
    let capture = domain::structure::SourceCaptureRef::new(
        revision_from_proto(source),
        domain::structure::AcquisitionId(capture.acquisition_id.clone()),
    )
    .map_err(|error| BindingError::Invalid(error.to_string()))?;
    SourceBinding::new(
        capture,
        hex::encode(&value.scope_fingerprint),
        value.generation_identity.clone(),
        value.dependencies.iter().map(revision_from_proto).collect(),
    )
    .map_err(|error| BindingError::Invalid(error.to_string()))
}

fn revision_to_proto(
    value: &SourceRevisionRef,
) -> crate::proto::meow::common::v1::SourceRevisionRef {
    crate::proto::meow::common::v1::SourceRevisionRef {
        case_id: value.case_id.clone(),
        source_id: value.source_id.clone(),
        revision: value.revision,
    }
}

fn revision_from_proto(
    value: &crate::proto::meow::common::v1::SourceRevisionRef,
) -> SourceRevisionRef {
    SourceRevisionRef {
        case_id: value.case_id.clone(),
        source_id: value.source_id.clone(),
        revision: value.revision,
    }
}
