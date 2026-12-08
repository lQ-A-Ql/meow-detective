use std::error::Error;

use domain::error::ServiceErrorCategory;
use source_kernel::resource_budget::ResourceError;
use transport::CommandError;

pub(crate) fn command_error<E>(error: E) -> CommandError
where
    E: Error + ServiceErrorCategory + 'static,
{
    if let Some(resource) = ResourceError::find(&error) {
        return CommandError::from_typed_service_error(*resource);
    }
    if let Some(error) = (&error as &dyn Error).downcast_ref::<std::io::Error>() {
        match error.kind() {
            std::io::ErrorKind::TimedOut => return CommandError::timeout(error.to_string()),
            std::io::ErrorKind::Interrupted => return CommandError::cancelled(error.to_string()),
            _ => {}
        }
    }
    CommandError::from_typed_service_error(error)
}

pub(crate) fn unclassified_command_error<E: Error + 'static>(error: E) -> CommandError {
    if let Some(resource) = ResourceError::find(&error) {
        return CommandError::from_typed_service_error(*resource);
    }
    CommandError::from_service_error(error)
}
