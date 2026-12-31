//! Case-owned storage for native source topology projections.

mod cleanup;
mod relations;
mod rows;
mod snapshots;
mod storage;

use std::marker::PhantomData;

use rusqlite::Connection;

use crate::{CaseAccessMode, CaseReadAccess, DbResult, ReadOnly};

pub struct TopologyProjectionRepo<'a, M: CaseAccessMode = ReadOnly> {
    conn: &'a Connection,
    mode: PhantomData<M>,
}

impl<'a, M: CaseAccessMode> TopologyProjectionRepo<'a, M> {
    pub fn new(session: &'a (impl CaseReadAccess<Mode = M> + ?Sized)) -> Self {
        Self::from_conn(crate::session::read_conn(session))
    }

    pub(crate) fn from_conn(conn: &'a Connection) -> Self {
        Self {
            conn,
            mode: PhantomData,
        }
    }

    pub fn membership_exists(&self, scope_id: &str, source_id: &str, role: &str) -> DbResult<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM linux_topology_memberships
             WHERE scope_id=?1 AND data_source_id=?2 AND role=?3)",
            rusqlite::params![scope_id, source_id, role],
            |row| row.get(0),
        )?)
    }

    pub fn edge_exists(
        &self,
        source_scope: &str,
        target_scope: &str,
        kind: &str,
    ) -> DbResult<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM linux_topology_edges
             WHERE source_scope_id=?1 AND target_scope_id=?2 AND edge_kind=?3)",
            rusqlite::params![source_scope, target_scope, kind],
            |row| row.get(0),
        )?)
    }
}
