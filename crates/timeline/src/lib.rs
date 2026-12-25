mod event_kind;
mod file_activity;
mod projection_policy;
mod timestamp_policy;

pub use event_kind::TimelineEventKind;
pub use file_activity::project_file_activity;
pub use projection_policy::{TimelineProjectionPolicy, TimelineProjectionPolicyError};
pub use timestamp_policy::is_meaningful_timestamp;

#[cfg(test)]
#[path = "../tests/unit/timeline.rs"]
mod tests;
