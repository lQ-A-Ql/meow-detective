//! Timeline activity and generation-scoped search metadata projections.

pub use crate::search_metadata_projection::{
    input_revision, publish_generation, MetadataProjection, MetadataProjectionInputChanged,
    SearchProjectionMarker, SEARCH_PROJECTION_MARKER_SCHEMA_VERSION,
};
pub use crate::timeline_projection::{
    materialize_file_activity, materialize_file_activity_unknown,
    materialize_file_activity_unknown_with_cancel,
    materialize_file_activity_unknown_with_cancel_and_identity,
    materialize_file_activity_with_identity, materialize_file_activity_with_identity_and_policy,
    materialize_file_activity_with_policy, materialize_file_activity_with_progress,
    plan_required_bytes, TimelineProgressCallback, TimelineProjectionError,
    TimelineProjectionStats, TimelineWork, TimelineWriteTimings,
};
