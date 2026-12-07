// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EvidenceTaskResult {
    #[prost(oneof = "evidence_task_result::Result", tags = "1, 2, 3, 4, 5, 6")]
    pub result: ::core::option::Option<evidence_task_result::Result>,
}
/// Nested message and enum types in `EvidenceTaskResult`.
pub mod evidence_task_result {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        CarvePng(super::super::super::super::carving::tasks::v1::CarvingSummary),
        #[prost(message, tag = "2")]
        CarveZip(super::super::super::super::carving::tasks::v1::CarvingSummary),
        #[prost(message, tag = "3")]
        Digest(super::super::super::super::digest::v1::EvidenceDigest),
        #[prost(message, tag = "4")]
        NestedImport(super::super::super::super::nested::v1::NestedMaterialized),
        #[prost(message, tag = "5")]
        ContentIndex(super::super::super::super::content::index::v1::ContentIndexSummary),
        #[prost(message, tag = "6")]
        RegistrySearch(super::super::super::super::registry::search::v1::RegistrySearchPage),
    }
}
// @@protoc_insertion_point(module)
