mod bootstrap;
mod coverage;
mod events;
mod failures;
mod planning;
mod primitives;
mod receipts;
mod requests;
mod responses;
mod selectors;
mod submission;

pub use primitives::{activity_state, run_reference, run_state, target_status};
pub use requests::{
    cancel_request, input_request, page_request, plan_request, receipt_request, retry_request,
    run_request,
};
pub use responses::{
    activities_response, events_response, input_response, receipt_response,
    reference_response, summary_response, targets_response,
};

use crate::CommandError;

fn required<T>(value: Option<T>, field: &'static str) -> Result<T, CommandError> {
    value.ok_or_else(|| CommandError::invalid_input(format!("{field} is required")))
}

fn invalid() -> CommandError {
    CommandError::invalid_input("Structure request contains an invalid value")
}
