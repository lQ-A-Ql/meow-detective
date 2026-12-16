//! Source control-plane storage (source.db): path layout, identity, path
//! safety, and opening.

pub(crate) mod connections;
pub(crate) mod database;
pub(crate) mod generation;
pub(crate) mod identity;
pub(crate) mod import_state;
pub(crate) mod opening;
pub(crate) mod path_safety;
pub(crate) mod paths;
pub(crate) mod sql;

pub use crate::migrations::runner::source_version_is_at_least;
pub use connections::{try_begin_generation_gc, SourceGenerationBusy, SourceGenerationGcGuard};
pub use generation::{
    bind_generation, bind_generation_if_current, bound_source_generation_root,
    configure_source_fjall, current_source_generation_root, generation_name,
};
pub use identity::{
    configure_source_identity, encode_source_scoped_id, parse_source_scoped_id, source_id,
    GlobalFileId,
};
pub use import_state::{read_import_target, record_import_target, ImportedSourceState};
pub use opening::{
    checkpoint_source_db, latest_source_schema_version, open_existing_source_database,
    open_registered_source_db, open_registered_source_db_read_only,
    open_registered_source_db_read_only_with_storage, open_registered_source_db_with_storage,
    open_source_database, open_source_database_read_only, open_source_db,
    registered_source_db_path, registered_source_index_dir,
    verify_registered_source_schema_current, verify_source_db_integrity,
};
pub use path_safety::{
    safe_case_managed_destination, safe_case_relative_path, safe_existing_case_path,
};
pub use paths::{
    canonical_source_db_rel_path, source_content_index_dir, source_db_path, source_dir,
    source_index_dir, source_staging_dir, SourceDbLocator,
};

/// Source registration defaults are built by the owner of the source schema registry.
pub fn source_storage(
    data_source_id: &str,
    platform: Option<&str>,
    profile: Option<String>,
) -> persistence_sqlite::repositories::DataSourceStorage {
    persistence_sqlite::repositories::DataSourceStorage {
        storage_model: "source_db".to_owned(),
        source_db_rel_path: Some(format!("sources/{data_source_id}/source.db")),
        index_rel_path: Some(format!("sources/{data_source_id}/index")),
        staging_rel_path: Some(format!("staging/{data_source_id}")),
        platform: platform.unwrap_or("unknown").to_owned(),
        profile,
        import_state: "pending".to_owned(),
        schema_version: Some(opening::latest_source_schema_version().to_owned()),
        last_error: None,
    }
}
