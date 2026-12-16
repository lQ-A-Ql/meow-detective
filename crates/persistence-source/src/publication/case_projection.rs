use persistence_sqlite::DbResult;

use crate::repositories::source_meta_repo::SourceMetaRepo;
use crate::session::{SourceReadAccess, SourceWriteTx};

const REQUESTED: &str = "case_projection_requested_generation";

pub fn request_in_transaction(connection: &SourceWriteTx<'_>, generation: &str) -> DbResult<()> {
    SourceMetaRepo::new(connection).write(REQUESTED, generation)
}

pub fn requested(connection: &(impl SourceReadAccess + ?Sized)) -> DbResult<Option<String>> {
    SourceMetaRepo::new(connection).read(REQUESTED)
}
