use crate::{CaseReadAccess, DbResult};
use domain::{
    analysis_query::{
        LinuxEvidenceSetListItemDto, LinuxTopologyEdgeSummaryDto, LinuxTopologyMemberSummaryDto,
        LinuxTopologyScopeSummaryDto,
    },
    CaseId,
};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::BTreeSet;

#[derive(Debug, Clone)]
pub struct LinuxImportSetSummaryRecord {
    pub id: String,
    pub name: String,
    pub root_path: String,
    pub state: String,
    pub member_count: u32,
    pub ready_count: u32,
    pub failed_count: u32,
}

#[derive(Debug, Clone)]
struct ScopeRow {
    id: String,
    kind: String,
    name: String,
    identity_state: String,
    status: String,
    completeness: String,
    diagnostics: Vec<String>,
}

pub struct LinuxClusterQueryRepo<'a> {
    conn: &'a Connection,
}

impl<'a> LinuxClusterQueryRepo<'a> {
    pub fn new(session: &'a (impl CaseReadAccess + ?Sized)) -> Self {
        Self {
            conn: crate::session::read_conn(session),
        }
    }
    pub fn list_import_sets(&self, case_id: &CaseId) -> DbResult<Vec<LinuxEvidenceSetListItemDto>> {
        let mut statement = self.conn.prepare(
            "SELECT id, name, import_state, member_count, ready_count, failed_count
         FROM linux_import_sets WHERE case_id = ?1 ORDER BY updated_at DESC, id DESC",
        )?;
        let rows = statement.query_map([&case_id.0], |row| {
            Ok(LinuxEvidenceSetListItemDto {
                import_set_id: row.get(0)?,
                name: row.get(1)?,
                state: row.get(2)?,
                member_count: row.get::<_, i64>(3)?.max(0) as u32,
                ready_count: row.get::<_, i64>(4)?.max(0) as u32,
                failed_count: row.get::<_, i64>(5)?.max(0) as u32,
            })
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(Into::into)
    }

    pub fn import_set(
        &self,
        case_id: &CaseId,
        import_set_id: &str,
    ) -> DbResult<Option<LinuxImportSetSummaryRecord>> {
        self.conn
            .query_row(
                "SELECT id, name, root_path, import_state, member_count, ready_count, failed_count
         FROM linux_import_sets WHERE id = ?1 AND case_id = ?2",
                params![import_set_id, case_id.0],
                |row| {
                    Ok(LinuxImportSetSummaryRecord {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        root_path: row.get(2)?,
                        state: row.get(3)?,
                        member_count: row.get::<_, i64>(4)?.max(0) as u32,
                        ready_count: row.get::<_, i64>(5)?.max(0) as u32,
                        failed_count: row.get::<_, i64>(6)?.max(0) as u32,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn scopes(
        &self,
        case_id: &CaseId,
        import_set_id: &str,
    ) -> DbResult<Vec<LinuxTopologyScopeSummaryDto>> {
        let mut statement = self.conn.prepare(
            "SELECT id, scope_kind, name, identity_state, status,
                evidence_completeness, diagnostics_json
         FROM linux_topology_scopes AS scope
         WHERE scope.case_id = ?1 AND EXISTS (
            SELECT 1 FROM linux_topology_memberships m
            JOIN linux_import_set_members b ON b.data_source_id=m.data_source_id
            WHERE m.scope_id=scope.id AND b.import_set_id=?2
         )
         ORDER BY id",
        )?;
        let rows = statement.query_map(params![case_id.0, import_set_id], |row| {
            Ok(ScopeRow {
                id: row.get(0)?,
                kind: row.get(1)?,
                name: row.get(2)?,
                identity_state: row.get(3)?,
                status: row.get(4)?,
                completeness: row.get(5)?,
                diagnostics: parse_diagnostics(&row.get::<_, String>(6)?),
            })
        })?;
        let mut scopes = Vec::new();
        for row in rows {
            let row = row?;
            let member_roles = self.scope_members(&row.id)?;
            let member_source_ids = member_roles
                .iter()
                .map(|member| member.data_source_id.clone())
                .collect::<Vec<_>>();
            scopes.push(LinuxTopologyScopeSummaryDto {
                id: row.id,
                kind: row.kind,
                name: row.name,
                identity_state: row.identity_state,
                status: row.status,
                evidence_completeness: row.completeness,
                member_count: member_source_ids.len() as u32,
                member_source_ids,
                member_roles,
                diagnostics: row.diagnostics,
            });
        }
        Ok(scopes)
    }

    pub fn scope_members(&self, scope_id: &str) -> DbResult<Vec<LinuxTopologyMemberSummaryDto>> {
        let mut statement = self.conn.prepare(
            "SELECT data_source_id, role, member_index, confidence
         FROM linux_topology_memberships
         WHERE scope_id = ?1 ORDER BY member_index, data_source_id",
        )?;
        let rows = statement.query_map([scope_id], |row| {
            Ok(LinuxTopologyMemberSummaryDto {
                data_source_id: row.get(0)?,
                role: row.get(1)?,
                member_index: row
                    .get::<_, Option<i64>>(2)?
                    .and_then(|value| u32::try_from(value).ok()),
                confidence: row.get(3)?,
            })
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(Into::into)
    }

    pub fn edges(
        &self,
        scope_ids: &BTreeSet<String>,
    ) -> DbResult<Vec<LinuxTopologyEdgeSummaryDto>> {
        let mut statement = self.conn.prepare(
            "SELECT source_scope_id, target_scope_id, edge_kind, confidence, provenance_json
         FROM linux_topology_edges ORDER BY source_scope_id, target_scope_id, edge_kind",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(LinuxTopologyEdgeSummaryDto {
                source_scope_id: row.get(0)?,
                target_scope_id: row.get(1)?,
                kind: row.get(2)?,
                confidence: row.get(3)?,
                provenance: row.get(4)?,
            })
        })?;
        rows.filter_map(|row| match row {
            Ok(edge)
                if scope_ids.contains(&edge.source_scope_id)
                    && scope_ids.contains(&edge.target_scope_id) =>
            {
                Some(Ok(edge))
            }
            Ok(_) => None,
            Err(error) => Some(Err(error)),
        })
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(Into::into)
    }
}

fn parse_diagnostics(value: &str) -> Vec<String> {
    serde_json::from_str(value).unwrap_or_else(|_| vec![value.to_string()])
}
