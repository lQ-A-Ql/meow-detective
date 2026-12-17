use domain::structure_query as model;

use crate::{
    proto::meow::structure::{
        inputs::v1 as inputs, query::v1 as query, receipts::v1 as receipts,
        submission::v1 as submission, v1 as wire,
    },
    CommandError,
};

pub fn run_request(value: wire::RunRequest) -> Result<model::RunRequest, CommandError> {
    let request = model::RunRequest {
        case_id: value.case_id,
        run_id: value.run_id,
    };
    request.validate().map_err(|_| super::invalid())?;
    Ok(request)
}

pub fn page_request(value: query::RunPageRequest) -> Result<model::RunPageRequest, CommandError> {
    let request = model::RunPageRequest {
        case_id: value.case_id,
        run_id: value.run_id,
        cursor: value.cursor,
        limit: u16::try_from(value.limit).map_err(|_| super::invalid())?,
        page_bytes: value.page_bytes,
    };
    request.validate().map_err(|_| super::invalid())?;
    Ok(request)
}

pub fn plan_request(
    value: submission::PlanRunRequest,
) -> Result<model::PlanRunRequest, CommandError> {
    let request = model::PlanRunRequest {
        submission: super::submission::input(super::required(value.submission, "submission")?)?,
        client_request_key: value.client_request_key,
    };
    request.validate().map_err(|_| super::invalid())?;
    Ok(request)
}

pub fn cancel_request(
    value: wire::CancelRunRequest,
) -> Result<model::CancelRunRequest, CommandError> {
    let request = model::CancelRunRequest {
        case_id: value.case_id,
        run_id: value.run_id,
        scope: scope(super::required(value.scope, "scope")?)?,
    };
    request.validate().map_err(|_| super::invalid())?;
    Ok(request)
}

pub fn retry_request(value: wire::RetryRunRequest) -> Result<model::RetryRunRequest, CommandError> {
    let request = model::RetryRunRequest {
        case_id: value.case_id,
        run_id: value.run_id,
        scope: scope(super::required(value.scope, "scope")?)?,
        client_request_key: value.client_request_key,
        regenerate_attempt_id: value.regenerate_attempt_id,
    };
    request.validate().map_err(|_| super::invalid())?;
    Ok(request)
}

fn scope(value: wire::RunScope) -> Result<model::RunScope, CommandError> {
    Ok(match super::required(value.scope, "scope")? {
        wire::run_scope::Scope::Run(_) => model::RunScope::Run,
        wire::run_scope::Scope::Targets(value) => model::RunScope::Targets {
            target_ids: value.target_ids,
        },
    })
}

pub fn receipt_request(
    value: receipts::ReceiptRequest,
) -> Result<model::ReceiptRequest, CommandError> {
    let request = model::ReceiptRequest {
        case_id: value.case_id,
        run_id: value.run_id,
        attempt_id: value.attempt_id,
        receipt_id: value.receipt_id,
    };
    request.validate().map_err(|_| super::invalid())?;
    Ok(request)
}

pub fn input_request(
    value: inputs::RunInputRequest,
) -> Result<model::RunInputRequest, CommandError> {
    let request = model::RunInputRequest {
        case_id: value.case_id,
        run_id: value.run_id,
        attempt_id: value.attempt_id,
        ticket_id: value.ticket_id,
    };
    request.validate().map_err(|_| super::invalid())?;
    Ok(request)
}
