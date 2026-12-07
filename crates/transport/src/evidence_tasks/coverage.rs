use domain::evidence_task::{ContentIndexCoverage, NestedImportRequest, NestedLineage};
use prost::Message;

use crate::{
    proto::meow::{content::index::v1 as index, nested::v1 as nested},
    CommandError,
};

pub fn coverage_request(
    value: index::ContentIndexCoverageRequest,
) -> Result<domain::structure::SourceRevisionRef, CommandError> {
    let source = super::source_revision(value.source_revision)?;
    super::require_case(&value.case_id, &source.case_id)?;
    Ok(source)
}

pub fn lineage_source(
    value: nested::GetNestedLineageRequest,
) -> Result<domain::structure::SourceRevisionRef, CommandError> {
    let source = super::source_revision(value.parent_source)?;
    super::require_case(&value.case_id, &source.case_id)?;
    Ok(source)
}

pub fn materialize_request(
    value: nested::MaterializeNestedRequest,
) -> Result<(String, NestedImportRequest), CommandError> {
    let file_ref = super::file_reference(value.file_ref)?;
    super::require_case(&value.case_id, file_ref.case_id())?;
    Ok((value.case_id, NestedImportRequest { file_ref }))
}

pub fn lineage_response(result: Result<Vec<NestedLineage>, CommandError>) -> Vec<u8> {
    use nested::get_nested_lineage_response::Result;
    let result = result.and_then(|items| {
        items
            .into_iter()
            .map(super::result::lineage)
            .collect::<std::result::Result<Vec<_>, CommandError>>()
    });
    nested::GetNestedLineageResponse {
        result: Some(match result {
            Ok(items) => Result::Value(nested::NestedLineages { items }),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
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
