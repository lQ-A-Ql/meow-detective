use domain::evidence_task::ContentIndexCoverage;
use prost::Message;

use crate::{proto::meow::content::index::v1 as index, CommandError};

pub fn coverage_request(
    value: index::ContentIndexCoverageRequest,
) -> Result<domain::structure::SourceRevisionRef, CommandError> {
    let source = super::source_revision(value.source_revision)?;
    super::require_case(&value.case_id, &source.case_id)?;
    Ok(source)
}

pub fn coverage_response(result: Result<ContentIndexCoverage, CommandError>) -> Vec<u8> {
    use index::content_index_coverage_response::Result;
    let result = result.and_then(coverage_to_proto);
    index::ContentIndexCoverageResponse {
        result: Some(match result {
            Ok(value) => Result::Value(value),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn coverage_to_proto(
    value: ContentIndexCoverage,
) -> std::result::Result<index::ContentIndexCoverage, CommandError> {
    Ok(index::ContentIndexCoverage {
        binding: Some(
            crate::binding::to_proto(&value.binding)
                .map_err(|error| CommandError::internal(error.to_string()))?,
        ),
        summary: Some(super::result::index_summary(value.summary)),
        stale: value.stale,
        input_fingerprint: value.input_fingerprint,
    })
}
