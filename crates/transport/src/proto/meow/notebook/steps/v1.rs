// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ListStepsRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "2")]
    pub step_kind: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(bool, optional, tag = "3")]
    pub success: ::core::option::Option<bool>,
    #[prost(uint32, optional, tag = "4")]
    pub limit: ::core::option::Option<u32>,
    #[prost(string, optional, tag = "5")]
    pub cursor: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct InvestigationStep {
    #[prost(string, tag = "1")]
    pub id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub step_kind: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub params_json: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub timestamp: ::prost::alloc::string::String,
    #[prost(uint64, optional, tag = "6")]
    pub duration_ms: ::core::option::Option<u64>,
    #[prost(string, optional, tag = "7")]
    pub case_state_hash: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(bool, optional, tag = "8")]
    pub success: ::core::option::Option<bool>,
    #[prost(string, optional, tag = "9")]
    pub error_code: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct StepList {
    #[prost(message, repeated, tag = "1")]
    pub steps: ::prost::alloc::vec::Vec<InvestigationStep>,
    #[prost(string, optional, tag = "2")]
    pub next_cursor: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct StepListResponse {
    #[prost(oneof = "step_list_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<step_list_response::Result>,
}
/// Nested message and enum types in `StepListResponse`.
pub mod step_list_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::StepList),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
// @@protoc_insertion_point(module)
