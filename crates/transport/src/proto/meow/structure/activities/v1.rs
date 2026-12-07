// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct StructureActivity {
    #[prost(string, tag = "1")]
    pub work_key: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub attempt_id: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub target_id: ::prost::alloc::string::String,
    #[prost(enumeration = "super::super::v1::ActivityState", tag = "4")]
    pub state: i32,
    #[prost(string, repeated, tag = "5")]
    pub dependencies: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(string, repeated, tag = "6")]
    pub input_capability_ids: ::prost::alloc::vec::Vec<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "7")]
    pub plan: ::core::option::Option<super::super::planning::v1::ActivityPlan>,
    #[prost(string, optional, tag = "8")]
    pub output_receipt: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(message, optional, tag = "9")]
    pub result: ::core::option::Option<super::super::bootstrap::v1::BootstrapResult>,
    #[prost(message, optional, tag = "10")]
    pub error: ::core::option::Option<super::super::failure::v1::TargetFailure>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ActivityPage {
    #[prost(message, optional, tag = "1")]
    pub snapshot: ::core::option::Option<super::super::query::v1::PageSnapshot>,
    #[prost(message, repeated, tag = "2")]
    pub entries: ::prost::alloc::vec::Vec<StructureActivity>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ActivityPageResponse {
    #[prost(oneof = "activity_page_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<activity_page_response::Result>,
}
/// Nested message and enum types in `ActivityPageResponse`.
pub mod activity_page_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::ActivityPage),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
// @@protoc_insertion_point(module)
