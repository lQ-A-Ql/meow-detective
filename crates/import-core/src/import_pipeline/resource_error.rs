use std::error::Error;

use source_kernel::resource_budget::ResourceError;
use transport::{CommandError, ServiceErrorCategory};

pub(crate) fn command_error<E>(error: E) -> CommandError
where
    E: Error + ServiceErrorCategory + 'static,
{
    if let Some(resource) = ResourceError::find(&error) {
        return CommandError::from_typed_service_error(*resource);
    }
    CommandError::from_typed_service_error(error)
}

pub(crate) fn unclassified_command_error<E: Error + 'static>(error: E) -> CommandError {
    if let Some(resource) = ResourceError::find(&error) {
        return CommandError::from_typed_service_error(*resource);
    }
    CommandError::from_service_error(error)
}
