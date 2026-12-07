// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EventFrame {
    #[prost(string, tag = "1")]
    pub event_id: ::prost::alloc::string::String,
    #[prost(string, tag = "2")]
    pub timestamp: ::prost::alloc::string::String,
    #[prost(
        oneof = "event_frame::Payload",
        tags = "3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25"
    )]
    pub payload: ::core::option::Option<event_frame::Payload>,
}
/// Nested message and enum types in `EventFrame`.
pub mod event_frame {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Payload {
        #[prost(message, tag = "3")]
        CaseOpened(super::super::lifecycle::v1::CaseOpened),
        #[prost(message, tag = "4")]
        CaseClosed(super::super::lifecycle::v1::CaseClosed),
        #[prost(message, tag = "5")]
        JobCreated(super::super::lifecycle::v1::JobMessage),
        #[prost(message, tag = "6")]
        JobStarted(super::super::lifecycle::v1::JobMessage),
        #[prost(message, tag = "7")]
        JobProgress(super::super::lifecycle::v1::JobProgress),
        #[prost(message, tag = "8")]
        JobCompleted(super::super::lifecycle::v1::JobMessage),
        #[prost(message, tag = "9")]
        JobFailed(super::super::lifecycle::v1::JobMessage),
        #[prost(message, tag = "10")]
        JobCancelled(super::super::lifecycle::v1::JobMessage),
        #[prost(message, tag = "11")]
        DataSourceImported(super::super::lifecycle::v1::SourceImported),
        #[prost(message, tag = "12")]
        ArtifactAdded(super::super::lifecycle::v1::ArtifactAdded),
        #[prost(message, tag = "13")]
        TimelineUpdated(super::super::lifecycle::v1::SourceProjection),
        #[prost(message, tag = "14")]
        SearchIndexProgress(super::super::lifecycle::v1::SearchIndexProgress),
        #[prost(message, tag = "15")]
        PartitionProgress(super::super::lifecycle::v1::PartitionProgress),
        #[prost(message, tag = "16")]
        ImportPhaseProgress(super::super::imports::v1::ImportPhaseProgress),
        #[prost(message, tag = "17")]
        ImportPartialResult(super::super::imports::v1::PartialResult),
        #[prost(message, tag = "18")]
        JobCancellation(super::super::imports::v1::JobCancellation),
        #[prost(message, tag = "19")]
        CacheIndexStatus(super::super::imports::v1::IndexCacheStatus),
        #[prost(message, tag = "20")]
        PerformanceReportReady(super::super::imports::v1::PerformanceReport),
        #[prost(message, tag = "21")]
        AnalysisExtractionProgress(super::super::analysis::v1::AnalysisExtractionProgress),
        #[prost(message, tag = "22")]
        FileExtractProgress(super::super::analysis::v1::FileExtractionProgress),
        #[prost(message, tag = "23")]
        CapabilityStatusChanged(super::super::lifecycle::v1::CapabilityStatusChanged),
        #[prost(message, tag = "24")]
        CapabilityProgress(super::super::lifecycle::v1::CapabilityProgress),
        #[prost(message, tag = "25")]
        StructureRunChanged(super::super::lifecycle::v1::StructureRunChanged),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SubscribeEventsRequest {
    #[prost(uint32, tag = "1")]
    pub channel_id: u32,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EventSubscription {
    #[prost(string, tag = "1")]
    pub subscription_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct SubscribeEventsResponse {
    #[prost(oneof = "subscribe_events_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<subscribe_events_response::Result>,
}
/// Nested message and enum types in `SubscribeEventsResponse`.
pub mod subscribe_events_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(message, tag = "1")]
        Value(super::EventSubscription),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct UnsubscribeEventsRequest {
    #[prost(string, tag = "1")]
    pub subscription_id: ::prost::alloc::string::String,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct UnsubscribeEventsResponse {
    #[prost(oneof = "unsubscribe_events_response::Result", tags = "1, 2")]
    pub result: ::core::option::Option<unsubscribe_events_response::Result>,
}
/// Nested message and enum types in `UnsubscribeEventsResponse`.
pub mod unsubscribe_events_response {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Result {
        #[prost(bool, tag = "1")]
        Value(bool),
        #[prost(message, tag = "2")]
        Error(super::super::super::common::v1::RpcError),
    }
}
// @@protoc_insertion_point(module)
