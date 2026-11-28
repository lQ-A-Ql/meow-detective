#[derive(Debug, thiserror::Error)]
pub enum StructureFactError {
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("structure fact graph is invalid: {0}")]
    Graph(String),
    #[error("requested source is missing: {0}")]
    MissingSource(String),
}

impl From<rusqlite::Error> for StructureFactError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(error.into())
    }
}
