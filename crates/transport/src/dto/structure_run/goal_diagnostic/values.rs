use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StructureGoalPlatformDto {
    Windows,
    Linux,
    Android,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StructureGoalProducerDto {
    #[serde(rename = "native-processing/process-graph")]
    Graph,
    #[serde(rename = "native-processing/process-platform")]
    Platform,
    #[serde(rename = "native-processing/process-artifacts")]
    Artifacts,
    #[serde(rename = "native-processing/process-search")]
    Search,
    #[serde(rename = "native-processing/process-timeline")]
    Timeline,
    #[serde(rename = "native-processing/process-android")]
    Android,
    #[serde(rename = "ceph-osd-metadata")]
    CephOsdMetadata,
    #[serde(rename = "cephfs-namespace")]
    CephFsNamespace,
    #[serde(rename = "kubernetes-metadata")]
    KubernetesMetadata,
    #[serde(rename = "guest-linux-artifacts")]
    GuestLinuxArtifacts,
    #[serde(rename = "ceph-osd-metadata/analyze-published-native-state")]
    CephOsdOperation,
    #[serde(rename = "cephfs-namespace/analyze-published-native-state")]
    CephFsOperation,
    #[serde(rename = "kubernetes-metadata/analyze-published-native-state")]
    KubernetesOperation,
    #[serde(rename = "guest-linux-artifacts/analyze-published-native-state")]
    GuestLinuxOperation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StructureGoalCapabilityDto {
    AcquiredBytes,
    ContainerMetadata,
    MemberMetadata,
    BlockRange,
    DeviceSet,
    CommittedTree,
    Namespace,
    FileRange,
    ObjectInventory,
    ObjectRange,
    KvInventory,
    KeyRange,
    LogFrames,
    EventRange,
    ResourceRecords,
    RuntimeState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StructureGoalEvidenceRequirementDto {
    Member,
    BackingVersion,
    NativeVersionWitness,
    NamespacePage,
    ReferencedContent,
    RuntimeSnapshot,
    DecryptionMaterial,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StructureGoalMetadataFailureDto {
    InvalidStructure,
    InvalidChecksum,
    Truncated,
    InvalidNativeOrder,
    InconsistentReferences,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StructureGoalConflictReasonDto {
    MemberIdentity,
    NativeVersion,
    InputChanged,
    PublicationOwner,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StructureGoalCancellationScopeDto {
    Target,
    Run,
    Source,
    Case,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StructureGoalResourceKindDto {
    Bytes,
    Metadata,
    Readers,
    Handles,
    Workers,
    Cpu,
    Catalogs,
    IoDomains,
    ActiveWork,
    DependencyDepth,
    MappingNodes,
    ReadOperations,
    DependencyEdges,
}
