use persistence_sqlite::{repositories::source_meta_repo::SourceMetaRepo, DbResult};
use rusqlite::{Connection, Transaction};

const REQUESTED: &str = "case_projection_requested_generation";

pub fn request_in_transaction(connection: &Transaction<'_>, generation: &str) -> DbResult<()> {
    SourceMetaRepo::new(connection).write(REQUESTED, generation)
}

pub fn requested(connection: &Connection) -> DbResult<Option<String>> {
    SourceMetaRepo::new(connection).read(REQUESTED)
}
