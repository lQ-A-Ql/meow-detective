use domain::structure::{SourceBinding, SourceRevisionRef};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum BindingDecodeError {
    #[error("evidence binding capture is missing")]
    MissingCapture,
    #[error("evidence binding capture source is missing")]
    MissingSource,
    #[error(transparent)]
    Identity(#[from] domain::structure::ViewModelError),
}

impl domain::error::ServiceErrorCategory for BindingDecodeError {
    fn category(&self) -> domain::error::ErrorCategory {
        domain::error::ErrorCategory::Validation
    }
}

#[derive(Debug, Error)]
pub enum BindingEncodeError {
    #[error(transparent)]
    Fingerprint(#[from] hex::FromHexError),
    #[error(transparent)]
    Identity(#[from] domain::structure::ViewModelError),
}

impl domain::error::ServiceErrorCategory for BindingEncodeError {
    fn category(&self) -> domain::error::ErrorCategory {
        domain::error::ErrorCategory::Internal
    }
}

pub fn to_proto(
    binding: &SourceBinding,
) -> Result<crate::proto::meow::evidence::v1::EvidenceBinding, BindingEncodeError> {
    use crate::proto::meow::common::v1 as common;
    use crate::proto::meow::evidence::v1 as evidence;

    binding.validate()?;
    Ok(evidence::EvidenceBinding {
        capture: Some(common::SourceCaptureRef {
            source: Some(revision_to_proto(&binding.capture().source)),
            acquisition_id: binding.capture().acquisition_id.as_str().to_owned(),
        }),
        scope_fingerprint: hex::decode(binding.scope_fingerprint())?,
        generation_identity: binding.generation_identity().to_owned(),
        dependencies: binding
            .dependencies()
            .iter()
            .map(revision_to_proto)
            .collect(),
    })
}

pub fn from_proto(
    value: &crate::proto::meow::evidence::v1::EvidenceBinding,
) -> Result<SourceBinding, BindingDecodeError> {
    let capture = value
        .capture
        .as_ref()
        .ok_or(BindingDecodeError::MissingCapture)?;
    let capture = capture_from_proto(capture)?;
    SourceBinding::from_canonical(
        capture,
        hex::encode(&value.scope_fingerprint),
        value.generation_identity.clone(),
        value.dependencies.iter().map(revision_from_proto).collect(),
    )
    .map_err(BindingDecodeError::from)
}

pub fn capture_from_proto(
    value: &crate::proto::meow::common::v1::SourceCaptureRef,
) -> Result<domain::structure::SourceCaptureRef, BindingDecodeError> {
    let source = value
        .source
        .as_ref()
        .ok_or(BindingDecodeError::MissingSource)?;
    Ok(domain::structure::SourceCaptureRef::new(
        revision_from_proto(source),
        domain::structure::AcquisitionId(value.acquisition_id.clone()),
    )?)
}

pub(crate) fn revision_to_proto(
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
