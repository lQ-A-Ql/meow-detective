use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use domain::DataSourceId;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceCapabilityRepo;
use persistence_sqlite::CaseReadSession;
use persistence_sqlite::DbError;
use persistence_sqlite::DbResult;

pub(super) fn generations(directory: &Path, source: &DataSourceId) -> DbResult<HashSet<PathBuf>> {
    let root = directory
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| DbError::System("source directory has no case root".into()))?;
    let connection = CaseReadSession::open(&root.join("app.db"))?;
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
