use prost::Message;
use transport::{proto::meow::notebook::steps::v1 as wire, CommandError};

pub(in super::super) fn step(
    value: persistence_sqlite::repositories::notebook_repo::InvestigationStep,
) -> Result<wire::InvestigationStep, CommandError> {
    let duration_ms = value
        .duration_ms
        .map(u64::try_from)
        .transpose()
        .map_err(|_| CommandError::internal("recorded investigation duration is negative"))?;
    Ok(wire::InvestigationStep {
        id: value.id,
        case_id: value.case_id,
        step_kind: value.step_kind,
        params_json: value.params_json,
        timestamp: value.timestamp,
        duration_ms,
        case_state_hash: value.case_state_hash,
        success: value.success,
        error_code: value.error_code,
    })
}

pub(in super::super) fn steps_response(
    result: Result<
        app_services::notebook_service::NotebookPage<
            persistence_sqlite::repositories::notebook_repo::InvestigationStep,
        >,
        CommandError,
    >,
) -> Vec<u8> {
    use wire::step_list_response::Result;
    let result = result.and_then(|page| {
        Ok(wire::StepList {
            steps: page
                .items
                .into_iter()
                .map(step)
                .collect::<std::result::Result<_, _>>()?,
            next_cursor: page.next_cursor,
        })
    });
    wire::StepListResponse {
        result: Some(match result {
            Ok(value) => Result::Value(value),
            Err(error) => Result::Error(transport::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}
