// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunInputRequest {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub run_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub attempt_id: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub ticket_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunInput {
    #[prost(string, tag = "1")]
    pub case_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub run_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub attempt_id: ::prost::alloc::string::String,
    #[prost(string, tag = "4")]
    pub ticket_id: ::prost::alloc::string::String,
    #[prost(string, tag = "5")]
    pub work_key: ::prost::alloc::string::String,
    #[prost(string, tag = "6")]
    pub input_subject_id: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "7")]
    pub definition: ::core::option::Option<super::super::planning::v1::BootstrapActivityPlan>,
    #[prost(string, repeated, tag = "8")]
    pub dependencies: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "9")]
    pub result: ::core::option::Option<super::super::bootstrap::v1::BootstrapResult>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunInputResponse {
    #[prost(oneof = "run_input_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<run_input_response::Result>,
}
/// Nested message and enum types in `RunInputResponse`.
pub mod run_input_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::RunInput),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
// @@protoc_insertion_point(module)
