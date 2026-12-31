mod error;
mod export;
mod facets;
pub(crate) mod fjall;
mod gate;
mod pagination;
mod projection_status;
mod query;
mod sources;

pub use error::TimelineServiceError;
pub use export::{query_timeline_filtered_for_case_instrumented, InstrumentedPage};
pub use facets::get_timeline_facets_for_case;
pub use pagination::query_timeline_filtered_for_case;
#[cfg(feature = "test-fixtures")]
pub use pagination::query_timeline_for_case;
pub use projection_status::get_timeline_projection_status;
pub(crate) use projection_status::read_source_status;
#[cfg(feature = "test-fixtures")]
pub use query::query_timeline_filtered;
pub use query::{
    count_timeline_events_for_case, get_timeline_event_by_id_for_case, query_timeline,
    TimelineQuery,
};
pub use timeline::TimelineProjectionPolicy;
