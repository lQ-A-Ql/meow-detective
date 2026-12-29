use rusqlite::Connection;

mod edges;
mod file_projection;
mod neighbors;
mod nodes;
mod snapshot;
mod writes;

pub use persistence_sqlite::repositories::{
    Direction, FileTreeProjectionPage, FileTreeProjectionRecord, GraphNeighborPage,
    GraphNodePageCursor, GraphSnapshot,
};

pub struct GraphRepo<'a, M: crate::session::SourceAccessMode = crate::session::ReadOnly> {
    conn: &'a Connection,
    mode: std::marker::PhantomData<M>,
}

impl<'a, M: crate::session::SourceAccessMode> GraphRepo<'a, M> {
    pub fn new(session: &'a (impl crate::session::SourceReadAccess<Mode = M> + ?Sized)) -> Self {
        Self::from_conn(crate::session::read_conn(session))
    }

    pub(crate) fn from_conn(conn: &'a Connection) -> Self {
        Self {
            conn,
            mode: std::marker::PhantomData,
        }
    }
}
