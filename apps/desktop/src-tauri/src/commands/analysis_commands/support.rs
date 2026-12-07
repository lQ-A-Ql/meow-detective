use transport::{commands::GetAnalysisSourceRequest, CommandError};

pub(super) use crate::commands::command_support::run_case_read_command as run_read_case_command;

pub(super) fn validate_source_request(
    request: &GetAnalysisSourceRequest,
) -> Result<(), CommandError> {
    request.validate().map_err(CommandError::invalid_input)
}
