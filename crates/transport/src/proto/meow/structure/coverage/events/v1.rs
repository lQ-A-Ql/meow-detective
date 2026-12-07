// @generated
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct NativeSequenceRange {
    #[prost(uint64, tag = "1")]
    pub first: u64,
    #[prost(uint64, tag = "2")]
    pub last_inclusive: u64,
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EventClock {
    #[prost(uint64, optional, tag = "5")]
    pub uncertainty_nanoseconds: ::core::option::Option<u64>,
    #[prost(oneof = "event_clock::Basis", tags = "1, 2, 3, 4")]
    pub basis: ::core::option::Option<event_clock::Basis>,
}
/// Nested message and enum types in `EventClock`.
pub mod event_clock {
    #[allow(clippy::derive_partial_eq_without_eq)]
    #[derive(Clone, PartialEq, ::prost::Oneof)]
    pub enum Basis {
        #[prost(message, tag = "1")]
        Utc(super::super::super::super::primitives::v1::Empty),
        #[prost(sint32, tag = "2")]
        FixedOffsetSeconds(i32),
        #[prost(message, tag = "3")]
        TimezoneUnknown(super::super::super::super::primitives::v1::Empty),
        #[prost(string, tag = "4")]
        MonotonicClockId(::prost::alloc::string::String),
    }
}
#[allow(clippy::derive_partial_eq_without_eq)]
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct EventCoverage {
    #[prost(message, optional, tag = "1")]
    pub context: ::core::option::Option<super::super::context::v1::CoverageContext>,
    #[prost(string, tag = "2")]
    pub sequence_domain: ::prost::alloc::string::String,
    #[prost(string, tag = "3")]
    pub native_ordering_id: ::prost::alloc::string::String,
    #[prost(message, repeated, tag = "4")]
    pub requested: ::prost::alloc::vec::Vec<NativeSequenceRange>,
    #[prost(message, repeated, tag = "5")]
    pub verified: ::prost::alloc::vec::Vec<NativeSequenceRange>,
    #[prost(message, repeated, tag = "6")]
    pub native_gaps: ::prost::alloc::vec::Vec<NativeSequenceRange>,
    #[prost(message, repeated, tag = "7")]
    pub unknown: ::prost::alloc::vec::Vec<NativeSequenceRange>,
    #[prost(message, repeated, tag = "8")]
    pub unreadable: ::prost::alloc::vec::Vec<NativeSequenceRange>,
    #[prost(string, tag = "9")]
    pub ordering: ::prost::alloc::string::String,
    #[prost(message, optional, tag = "10")]
    pub event_clock: ::core::option::Option<EventClock>,
    #[prost(message, optional, tag = "11")]
    pub observation_clock: ::core::option::Option<EventClock>,
    #[prost(message, optional, tag = "12")]
    pub receipt_clock: ::core::option::Option<EventClock>,
}
// @@protoc_insertion_point(module)
