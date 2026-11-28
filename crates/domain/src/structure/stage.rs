use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StructureStage {
    SourceFreeze,
    BoundedDiscovery,
    IdentityBinding,
    VersionSelection,
    TargetPlanning,
    ReadVerification,
    AtomicPublication,
    InvestigationAnalysis,
}
