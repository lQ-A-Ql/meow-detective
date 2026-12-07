// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct ActivityStateChanged {
    #[prost(string, tag = "1")]
    pub work_key: ::prost::alloc::string::String,
    #[prost(enumeration = "super::super::v1::ActivityState", tag = "2")]
    pub state: i32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GoalMetadata {
    #[prost(string, tag = "1")]
    pub consumer_id: ::prost::alloc::string::String,
    #[prost(enumeration = "super::super::primitives::v1::Goal", tag = "2")]
    pub goal: i32,
    #[prost(string, optional, tag = "3")]
    pub profile_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(enumeration = "super::super::v1::TargetStatus", tag = "4")]
    pub status: i32,
    #[prost(message, optional, tag = "5")]
    pub error: ::core::option::Option<super::super::failure::v1::GoalFailure>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GoalSupport {
    #[prost(string, tag = "1")]
    pub consumer_id: ::prost::alloc::string::String,
    #[prost(enumeration = "super::super::primitives::v1::Goal", tag = "2")]
    pub goal: i32,
    #[prost(string, optional, tag = "3")]
    pub profile_id: ::core::option::Option<::prost::alloc::string::String>,
    #[prost(string, tag = "4")]
    pub work_key: ::prost::alloc::string::String,
    #[prost(string, optional, tag = "5")]
    pub evidence_id: ::core::option::Option<::prost::alloc::string::String>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CheckpointSaved {
    #[prost(string, tag = "1")]
    pub work_key: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub checkpoint_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct RunEvent {
    #[prost(string, tag = "1")]
    pub run_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub attempt_id: ::prost::alloc::string::String,
    #[prost(uint64, tag = "3")]
    pub sequence: u64,
    #[prost(oneof = "run_event::Event", tags = "4, 5, 6, 7, 8, 9, 10")]
    pub event: ::core::option::Option<run_event::Event>,
}
/// Nested message and enum types in `RunEvent`.
pub mod run_event {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Event {
        #[prost(enumeration = "super::super::super::v1::RunState", tag = "4")]
        StateChanged(i32),
        #[prost(string, tag = "5")]
        ActivityRegistered(::prost::alloc::string::String),
        #[prost(message, tag = "6")]
        ActivityStateChanged(super::ActivityStateChanged),
        #[prost(string, tag = "7")]
        TargetRecorded(::prost::alloc::string::String),
        #[prost(message, tag = "8")]
        GoalResultRecorded(super::GoalMetadata),
        #[prost(message, tag = "9")]
        GoalSupportRecorded(super::GoalSupport),
        #[prost(message, tag = "10")]
        CheckpointSaved(super::CheckpointSaved),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EventPage {
    #[prost(message, optional, tag = "1")]
    pub snapshot: ::core::option::Option<super::super::query::v1::PageSnapshot>,
    #[prost(message, repeated, tag = "2")]
    pub entries: ::prost::alloc::vec::Vec<RunEvent>,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EventPageResponse {
    #[prost(oneof = "event_page_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<event_page_response::Result>,
}
/// Nested message and enum types in `EventPageResponse`.
pub mod event_page_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::EventPage),
        #[prost(message, tag = "2")]
        Error(super::super::super::super::common::v1::RpcError),
    }
}
// @@protoc_insertion_point(module)
