mod binding;
mod body;
mod confirmed;
mod pagination;
mod query;
mod receipt;
mod run_scopes;
mod write;

pub use binding::StructureReceiptScope;
pub use pagination::{StructureReceiptCursor, StructureReceiptPage, StructureReceiptPageRequest};
pub use receipt::StoredStructureReceipt;
pub use run_scopes::{
    StructureReceiptRunCursor, StructureReceiptRunPage, StructureReceiptRunPageRequest,
};

use rusqlite::Connection;

use crate::DbError;

pub const MAX_STRUCTURE_RECEIPT_BYTES: usize = 256 * 1024;
pub const MAX_STRUCTURE_RECEIPT_PAGE_BYTES: u32 = 4 * 1024 * 1024;
pub const MAX_STRUCTURE_RECEIPT_PAGE_ROWS: u16 = 512;

pub type StructureReceiptResult<T> = Result<T, StructureReceiptError>;

#[derive(Debug, thiserror::Error)]
pub enum StructureReceiptError {
    #[error(transparent)]
    Database(#[from] DbError),
    #[error("structure receipt is invalid: {0}")]
    Invalid(&'static str),
    #[error("structure receipt native validation failed: {0}")]
    InvalidReceipt(String),
    #[error("structure receipt does not match its case, source, attempt or owner")]
    Binding,
    #[error("structure receipt identity already has a different immutable record")]
    Conflict,
    #[error("structure receipt write lost its active run owner")]
    LostOwner,
    #[error("structure receipt dependency revisions are no longer current")]
    StaleDependencies,
    #[error("structure receipt exceeds its storage bound: {0}")]
    Limit(&'static str),
    #[error("structure receipt page cursor does not match the query")]
    InvalidCursor,
}

impl From<rusqlite::Error> for StructureReceiptError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(DbError::from(error))
    }
}

pub struct StructureReceiptRepo<'a, M: crate::CaseAccessMode = crate::ReadOnly> {
    conn: &'a Connection,
    mode: std::marker::PhantomData<M>,
}

impl<'a, M: crate::CaseAccessMode> StructureReceiptRepo<'a, M> {
    pub fn new(session: &'a (impl crate::CaseReadAccess<Mode = M> + ?Sized)) -> Self {
        Self::from_conn(crate::session::read_conn(session))
    }

    pub(crate) fn from_conn(conn: &'a Connection) -> Self {
        Self {
            conn,
            mode: std::marker::PhantomData,
        }
    }
}
