mod error;
mod export;
mod facets;
pub(crate) mod fjall;
mod gate;
mod pagination;
mod projection_status;
mod query;
mod rebuild;

pub use error::TimelineServiceError;
pub use export::{
    query_timeline_filtered_for_case_instrumented, query_timeline_filtered_instrumented,
    query_timeline_for_case_instrumented, query_timeline_instrumented, InstrumentedPage,
};
pub use facets::get_timeline_facets_for_case;
pub use import_core::timeline_projection::{
    materialize_file_activity, materialize_file_activity_unknown,
    materialize_file_activity_unknown_with_cancel,
    materialize_file_activity_unknown_with_cancel_and_identity,
    materialize_file_activity_with_identity, materialize_file_activity_with_identity_and_policy,
    materialize_file_activity_with_policy, TimelineProjectionError, TimelineProjectionStats,
    TimelineWriteTimings,
};
pub use pagination::{
    query_timeline_aggregated, query_timeline_filtered_for_case, query_timeline_for_case,
};
pub use projection_status::get_timeline_projection_status;
pub(crate) use projection_status::read_source_status;
pub use query::{
    count_timeline_events_for_case, get_timeline_event_by_id, get_timeline_event_by_id_for_case,
    query_timeline, query_timeline_filtered, TimelineQuery,
};
pub use rebuild::{
    acquire_rebuild_guard, rebuild_timeline_projection, rebuild_timeline_projection_with_progress,
};
pub use timeline::TimelineProjectionPolicy;
