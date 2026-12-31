use crate::connection::DbResult;
use rusqlite::{params, Connection, OptionalExtension};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LinuxTopologyScopeRecord {
    pub id: String,
    pub case_id: String,
    pub scope_kind: String,
    pub name: String,
    pub identity_state: String,
    pub identity_fingerprint: Option<String>,
    pub status: String,
    pub evidence_completeness: String,
    pub diagnostics_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxTopologyScopeSummary {
    pub id: String,
    pub scope_kind: String,
    pub name: String,
    pub status: String,
    pub member_count: u32,
}

impl LinuxTopologyScopeSummary {
    pub fn is_ready_ceph(&self) -> bool {
        self.scope_kind == domain::TopologyScopeKind::Ceph.as_str() && self.status == "ready"
    }
}

const SUMMARY: &str = "SELECT s.id, s.scope_kind, s.name, s.status,
    (SELECT COUNT(*) FROM linux_topology_memberships m WHERE m.scope_id=s.id)
    FROM linux_topology_scopes s WHERE s.case_id=?1";

fn summary(row: &rusqlite::Row<'_>) -> rusqlite::Result<LinuxTopologyScopeSummary> {
    Ok(LinuxTopologyScopeSummary {
        id: row.get(0)?,
        scope_kind: row.get(1)?,
        name: row.get(2)?,
        status: row.get(3)?,
        member_count: row.get(4)?,
    })
}

pub struct LinuxTopologyScopeRepo<'a, M: crate::CaseAccessMode = crate::ReadOnly> {
    conn: &'a Connection,
    mode: std::marker::PhantomData<M>,
}

impl<'a, M: crate::CaseAccessMode> LinuxTopologyScopeRepo<'a, M> {
    pub fn new(session: &'a (impl crate::CaseReadAccess<Mode = M> + ?Sized)) -> Self {
        Self::from_conn(crate::session::read_conn(session))
    }

    pub(crate) fn from_conn(conn: &'a Connection) -> Self {
        Self {
            conn,
            mode: std::marker::PhantomData,
        }
    }

    pub fn case_memberships(&self, case_id: &str) -> DbResult<Vec<LinuxTopologyScopeMembership>> {
        let mut statement = self.conn.prepare(
            "SELECT scope.id, scope.scope_kind, scope.name, member.data_source_id,
                    member.confidence, member.provenance_json
             FROM linux_topology_scopes AS scope
             JOIN linux_topology_memberships AS member ON member.scope_id = scope.id
             WHERE scope.case_id = ?1 ORDER BY scope.id, member.data_source_id",
        )?;
        let rows = statement.query_map([case_id], |row| {
            Ok(LinuxTopologyScopeMembership {
                scope_id: row.get(0)?,
                scope_kind: row.get(1)?,
                scope_name: row.get(2)?,
                data_source_id: row.get(3)?,
                confidence: row.get(4)?,
                provenance_json: row.get(5)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn insert(&self, record: &LinuxTopologyScopeRecord) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "INSERT INTO linux_topology_scopes (
                id, case_id, scope_kind, name, identity_state, identity_fingerprint,
                status, evidence_completeness, diagnostics_json
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                record.id,
                record.case_id,
                record.scope_kind,
                record.name,
                record.identity_state,
                record.identity_fingerprint,
                record.status,
                record.evidence_completeness,
                record.diagnostics_json,
            ],
        )?;
        Ok(())
    }

    pub fn delete(&self, scope_id: &str) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "DELETE FROM linux_topology_scopes WHERE id = ?1",
            [scope_id],
        )?;
        Ok(())
    }

    pub fn find_summary(
        &self,
        case_id: &str,
        scope_id: &str,
    ) -> DbResult<Option<LinuxTopologyScopeSummary>> {
        Ok(self
            .conn
            .prepare_cached(&format!("{SUMMARY} AND s.id=?2"))?
            .query_row(params![case_id, scope_id], summary)
            .optional()?)
    }

    pub fn find_for_source(
        &self,
        case_id: &str,
        data_source_id: &str,
        scope_kind: &str,
    ) -> DbResult<Option<LinuxTopologyScopeSummary>> {
        Ok(self
            .conn
            .prepare_cached(&format!(
                "{SUMMARY} AND s.scope_kind=?2 AND s.id IN (
                    SELECT scope_id FROM linux_topology_memberships WHERE data_source_id=?3
                 ) ORDER BY s.id LIMIT 1"
            ))?
            .query_row(params![case_id, scope_kind, data_source_id], summary)
            .optional()?)
    }
}

pub struct LinuxTopologyScopeMembership {
    pub scope_id: String,
    pub scope_kind: String,
    pub scope_name: String,
    pub data_source_id: String,
    pub confidence: String,
    pub provenance_json: String,
}

#[cfg(test)]
#[path = "../../../tests/unit/repositories/linux_topology_repo.rs"]
mod tests;
