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
    pub case_id: String,
    pub scope_kind: String,
    pub name: String,
    pub status: String,
    pub evidence_completeness: String,
    pub member_count: u32,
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

    pub fn find_kind(&self, scope_id: &str) -> DbResult<Option<String>> {
        self.conn
            .query_row(
                "SELECT scope_kind FROM linux_topology_scopes WHERE id = ?1",
                [scope_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn find_summary_by_id(
        &self,
        scope_id: &str,
    ) -> DbResult<Option<LinuxTopologyScopeSummary>> {
        let case_id: Option<String> = self
            .conn
            .query_row(
                "SELECT case_id FROM linux_topology_scopes WHERE id=?1",
                [scope_id],
                |row| row.get(0),
            )
            .optional()?;
        match case_id {
            Some(case_id) => self.find_summary(&case_id, scope_id),
            None => Ok(None),
        }
    }

    pub fn find_summary(
        &self,
        case_id: &str,
        scope_id: &str,
    ) -> DbResult<Option<LinuxTopologyScopeSummary>> {
        self.conn
            .query_row(
                "SELECT scope.id, scope.case_id, scope.scope_kind, scope.name,
                    scope.status, scope.evidence_completeness,
                    COUNT(membership.data_source_id)
             FROM linux_topology_scopes AS scope
             LEFT JOIN linux_topology_memberships AS membership
               ON membership.scope_id = scope.id
             WHERE scope.id = ?1 AND scope.case_id = ?2
             GROUP BY scope.id, scope.case_id, scope.scope_kind, scope.name,
                      scope.status, scope.evidence_completeness",
                params![scope_id, case_id],
                |row| {
                    Ok(LinuxTopologyScopeSummary {
                        id: row.get(0)?,
                        case_id: row.get(1)?,
                        scope_kind: row.get(2)?,
                        name: row.get(3)?,
                        status: row.get(4)?,
                        evidence_completeness: row.get(5)?,
                        member_count: row.get::<_, i64>(6)?.max(0) as u32,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn find_for_source(
        &self,
        case_id: &str,
        data_source_id: &str,
        scope_kind: &str,
    ) -> DbResult<Option<LinuxTopologyScopeSummary>> {
        self.conn
            .query_row(
                "SELECT scope.id, scope.case_id, scope.scope_kind, scope.name,
                        scope.status, scope.evidence_completeness,
                        COUNT(membership.data_source_id)
                 FROM linux_topology_scopes AS scope
                 JOIN linux_topology_memberships AS membership
                   ON membership.scope_id = scope.id
                 WHERE scope.case_id = ?1
                   AND scope.scope_kind = ?2
                   AND membership.data_source_id = ?3
                 GROUP BY scope.id, scope.case_id, scope.scope_kind, scope.name,
                          scope.status, scope.evidence_completeness
                 ORDER BY scope.id ASC
                 LIMIT 1",
                params![case_id, scope_kind, data_source_id],
                |row| {
                    Ok(LinuxTopologyScopeSummary {
                        id: row.get(0)?,
                        case_id: row.get(1)?,
                        scope_kind: row.get(2)?,
                        name: row.get(3)?,
                        status: row.get(4)?,
                        evidence_completeness: row.get(5)?,
                        member_count: row.get::<_, i64>(6)?.max(0) as u32,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn find_for_import_set(
        &self,
        case_id: &str,
        import_set_id: &str,
        scope_kind: &str,
    ) -> DbResult<Option<LinuxTopologyScopeSummary>> {
        self.conn
            .query_row(
                "SELECT scope.id, scope.case_id, scope.scope_kind, scope.name,
                        scope.status, scope.evidence_completeness,
                        COUNT(membership.data_source_id)
                 FROM linux_topology_scopes AS scope
                 LEFT JOIN linux_topology_memberships AS membership
                   ON membership.scope_id = scope.id
                 WHERE scope.case_id = ?1 AND scope.scope_kind = ?2
                   AND scope.id LIKE ?3
                 GROUP BY scope.id, scope.case_id, scope.scope_kind, scope.name,
                          scope.status, scope.evidence_completeness
                 ORDER BY scope.id ASC LIMIT 1",
                params![case_id, scope_kind, format!("scope:%:{import_set_id}%")],
                |row| {
                    Ok(LinuxTopologyScopeSummary {
                        id: row.get(0)?,
                        case_id: row.get(1)?,
                        scope_kind: row.get(2)?,
                        name: row.get(3)?,
                        status: row.get(4)?,
                        evidence_completeness: row.get(5)?,
                        member_count: row.get::<_, i64>(6)?.max(0) as u32,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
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
#[path = "../../tests/unit/repositories/linux_topology_repo.rs"]
mod tests;
