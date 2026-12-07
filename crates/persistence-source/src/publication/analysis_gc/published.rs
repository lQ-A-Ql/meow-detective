use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use domain::DataSourceId;
use persistence_sqlite::{
    repositories::{datasource_repo::DataSourceRepo, source_capability_repo::SourceCapabilityRepo},
    DbError, DbResult,
};

pub(super) fn generations(directory: &Path, source: &DataSourceId) -> DbResult<HashSet<PathBuf>> {
    let root = directory
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| DbError::System("source directory has no case root".into()))?;
    let connection = persistence_sqlite::open_existing_case_read_only(&root.join("app.db"))?;
    let case = DataSourceRepo::new(&connection).case_id(source)?;
    SourceCapabilityRepo::new(&connection)
        .result_generations(&case.0, &source.0)?
        .into_iter()
        .map(|name| {
            crate::control::generation::validate_generation_name(&name)?;
            Ok(directory.join(name))
        })
        .collect()
}
