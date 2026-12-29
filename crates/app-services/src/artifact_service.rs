mod aggregation;
mod error;
mod family_facets;
mod query;
mod source_routing;

pub use aggregation::get_artifact_rows_page_with_cursor_for_case;
#[cfg(feature = "test-fixtures")]
pub use aggregation::{get_artifact_rows_for_case, get_artifact_rows_page_for_case};
pub use error::ArtifactServiceError;
pub use family_facets::{get_artifact_families_for_case, get_artifact_family_counts_for_case};
#[cfg(feature = "test-fixtures")]
pub use query::get_artifact_family_counts;
pub use source_routing::get_artifact_row_by_id_for_case;

pub(crate) use family_facets::{
    get_source_attributed_artifact_family_counts_for_case, SourceArtifactFamilyCount,
};
pub(crate) use query::artifact_to_row;

#[cfg(test)]
#[path = "../tests/unit/artifact_service.rs"]
mod tests;
