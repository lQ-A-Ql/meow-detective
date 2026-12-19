//! Source configuration, platform selection and import input validation.
mod error;
mod prepare;

pub use error::ImportSourceConfigError;
pub use prepare::{
    prepare_import_source_config, prepare_import_source_config_from_path,
    prepare_import_source_config_from_path_with_kind, prepare_import_source_config_with_kind,
    ImportSetMemberConfig, ImportSourceConfig, ImportSourceMode,
};

#[cfg(test)]
#[path = "../tests/unit/import_precheck.rs"]
mod tests;
