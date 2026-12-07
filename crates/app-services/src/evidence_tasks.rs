mod digest;
mod execute;
mod input;
mod lifecycle;
mod planning;
mod record;
pub use digest::execute as execute_digest;
pub use execute::execute_carving;

pub use input::{fingerprint, PreparedRegistryInput, PreparedTaskInput};
pub use lifecycle::{finish, get, progress};
pub use planning::{plan, plan_relaunch};

pub struct EvidenceTaskPlan {
    pub task: domain::evidence_task::EvidenceTask,
    pub request: domain::evidence_task::EvidenceTaskRequest,
    pub input: PreparedTaskInput,
    pub launch: bool,
}
