mod pages;

use crate::{
    proto::meow::structure::{
        inputs::v1 as inputs, query::v1 as query, receipts::v1 as receipts, v1 as wire,
    },
    CommandError,
};
use domain::{structure::RunReference, structure_query as model};
use prost::Message;

pub use pages::{
    activities_response, activity_sizing, event_sizing, events_response, target_sizing,
    targets_response,
};

pub fn summary_response(result: Result<model::RunSummary, CommandError>) -> Vec<u8> {
    use query::run_summary_response::Result;
    query::RunSummaryResponse {
        result: Some(match result {
            Ok(value) => Result::Value(Box::new(query::RunSummary {
                reference: Some(super::primitives::run_reference(value.reference)),
                attempt_number: value.attempt_number,
                event_sequence: value.event_sequence,
                query_version: value.query_version,
                target_count: value.target_count,
                activity_count: value.activity_count,
                discovery: value.discovery.map(|usage| query::DiscoveryUsage {
                    steps: usage.steps,
                    step_limit: usage.step_limit,
                    views: usage.views,
                    view_limit: usage.view_limit,
                    max_children: usage.max_children,
                    child_limit: usage.child_limit,
                }),
                can_cancel: value.can_cancel,
                can_regenerate: value.can_regenerate,
                recovery_failure: value
                    .recovery_failure
                    .map(|failure| query::RunRecoveryFailure {
                        stage: failure.stage.as_str().into(),
                        code: failure.code.as_str().into(),
                        message: failure.message().into(),
                        retryable: failure.retryable(),
                    }),
                plan: value.plan.map(|value| query::RunPlan {
                    request_sha256: value.request_sha256,
                    submission: Some(super::submission::output(&value.submission)),
                }),
            })),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn reference_response(result: Result<RunReference, CommandError>) -> Vec<u8> {
    use wire::run_reference_response::Result;
    wire::RunReferenceResponse {
        result: Some(match result {
            Ok(value) => Result::Value(super::primitives::run_reference(value)),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn receipt_response(result: Result<model::StructureReceipt, CommandError>) -> Vec<u8> {
    use receipts::receipt_response::Result;
    receipts::ReceiptResponse {
        result: Some(match result {
            Ok(value) => Result::Value(Box::new(super::receipts::output(value))),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn input_response(result: Result<model::RunInput, CommandError>) -> Vec<u8> {
    use inputs::run_input_response::Result;
    inputs::RunInputResponse {
        result: Some(match result {
            Ok(value) => Result::Value(Box::new(inputs::RunInput {
                case_id: value.case_id,
                run_id: value.run_id,
                attempt_id: value.attempt_id,
                ticket_id: value.ticket_id,
                work_key: value.work_key,
                input_subject_id: value.input_subject_id,
                definition: Some(super::planning::bootstrap(&value.definition)),
                dependencies: value.definition.dependencies.into_iter().collect(),
                result: Some(super::bootstrap::output(&value.result)),
            })),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}
