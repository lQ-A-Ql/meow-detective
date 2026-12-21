//! Case-scoped operations consumed by protocol adapters. Implementations belong to app-services.
mod binding;
mod files;
pub use binding::{verify_case_binding, CaseBindingError};
mod queries;
mod tasks;
use domain::error::{ErrorCategory, ServiceErrorCategory};
pub use files::{FileCase, FileOperations, FileRuntime, FileWriteCase};
pub use queries::QueryOperations;
pub use tasks::{
    ReportTaskAdmission, SubmissionError, SubmissionOperations, TaskOperations, TaskSubmission,
};

pub trait Operations: FileOperations + QueryOperations + TaskOperations + Send + Sync {}
impl<T: FileOperations + QueryOperations + TaskOperations + Send + Sync> Operations for T {}

trait Classified: std::error::Error + ServiceErrorCategory + Send + Sync {}
impl<T: std::error::Error + ServiceErrorCategory + Send + Sync> Classified for T {}

#[derive(Debug)]
pub struct OperationError(Box<dyn Classified>);

impl std::fmt::Display for OperationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.0, f)
    }
}

impl std::error::Error for OperationError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.0.as_ref())
    }
}

impl OperationError {
    pub fn new(
        error: impl std::error::Error + ServiceErrorCategory + Send + Sync + 'static,
    ) -> Self {
        Self(Box::new(error))
    }
}
impl ServiceErrorCategory for OperationError {
    fn category(&self) -> ErrorCategory {
        self.0.category()
    }
    fn code(&self) -> Option<&'static str> {
        self.0.code()
    }
    fn user_message(&self) -> Option<&'static str> {
        self.0.user_message()
    }
    fn recoverable(&self) -> Option<bool> {
        self.0.recoverable()
    }
    fn safe_details(&self) -> Option<serde_json::Value> {
        self.0.safe_details()
    }
    fn suggestion(&self) -> Option<&'static str> {
        self.0.suggestion()
    }
}
