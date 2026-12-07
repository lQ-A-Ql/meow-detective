use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TaskProgressWorkDto {
    TimelineIdentity,
    TimelineWorkspace,
    TimelineEvents,
    TimelineGraphPrepare,
    TimelineGraph,
}
