mod digest;
mod error;
mod execute;
mod input;
mod lifecycle;
mod nested;
pub use nested::execute_nested;
mod planning;
mod record;
mod result;
pub use digest::execute as execute_digest;
pub use error::EvidenceTaskError;
pub use execute::execute_carving;

pub(crate) use input::source_fingerprint;
pub use input::{fingerprint, PreparedRegistryInput, PreparedTaskInput};
pub use lifecycle::{finish, get, progress, request_cancel};
pub use planning::{plan, plan_in_transaction, plan_relaunch};

pub struct EvidenceTaskPlan {
    pub task: domain::evidence_task::EvidenceTask,
    pub request: domain::evidence_task::EvidenceTaskRequest,
    pub input: PreparedTaskInput,
    pub launch: bool,
}
