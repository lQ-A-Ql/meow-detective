use crate::{CaseReadAccess, DbError, DbResult};
use domain::{
    analysis_query::{
        LinuxEvidenceSetListItemDto, LinuxTopologyEdgeSummaryDto, LinuxTopologyMemberSummaryDto,
        LinuxTopologyScopeSummaryDto,
    },
    CaseId,
};
use rusqlite::{params, Connection, OptionalExtension};

pub struct LinuxClusterQueryRepo<'a> {
    conn: &'a Connection,
}

fn import_summary(row: &rusqlite::Row<'_>) -> rusqlite::Result<LinuxEvidenceSetListItemDto> {
    Ok(LinuxEvidenceSetListItemDto {
        import_set_id: row.get(0)?,
        name: row.get(1)?,
        state: row.get(2)?,
        member_count: row.get(3)?,
        ready_count: row.get(4)?,
        failed_count: row.get(5)?,
    })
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
        let rows = statement.query_map([&case_id.0], import_summary)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn import_set(
        &self,
        case_id: &CaseId,
        import_set_id: &str,
    ) -> DbResult<Option<(LinuxEvidenceSetListItemDto, String)>> {
        self.conn
            .query_row(
                "SELECT id, name, import_state, member_count, ready_count, failed_count, root_path
                 FROM linux_import_sets WHERE id = ?1 AND case_id = ?2",
                params![import_set_id, case_id.0],
                |row| Ok((import_summary(row)?, row.get(6)?)),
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
            "SELECT s.id,s.scope_kind,s.name,s.identity_state,s.status,
                    s.evidence_completeness,s.diagnostics_json,
                    m.data_source_id,m.role,m.member_index,m.confidence
             FROM linux_topology_scopes s
             JOIN linux_topology_memberships m ON m.scope_id=s.id
             WHERE s.case_id=?1 AND s.id IN (
                 SELECT t.scope_id FROM linux_import_set_members b
                 JOIN linux_topology_memberships t ON t.data_source_id=b.data_source_id
                 WHERE b.import_set_id=?2
             )
             ORDER BY s.id,m.member_index,m.data_source_id,m.role",
        )?;
        let mut rows = statement.query(params![case_id.0, import_set_id])?;
        let mut scopes = Vec::<LinuxTopologyScopeSummaryDto>::new();
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            if scopes.last().is_none_or(|scope| scope.id != id) {
                scopes.push(LinuxTopologyScopeSummaryDto {
                    id,
                    kind: row.get(1)?,
                    name: row.get(2)?,
                    identity_state: row.get(3)?,
                    status: row.get(4)?,
                    evidence_completeness: row.get(5)?,
                    diagnostics: serde_json::from_str(&row.get::<_, String>(6)?)
                        .map_err(|error| DbError::System(error.to_string()))?,
                    member_count: 0,
                    member_source_ids: Vec::new(),
                    member_roles: Vec::new(),
                });
            }
            let scope = scopes.last_mut().expect("ordered membership has a scope");
            let data_source_id: String = row.get(7)?;
            scope.member_count += 1;
            scope.member_source_ids.push(data_source_id.clone());
            scope.member_roles.push(LinuxTopologyMemberSummaryDto {
                data_source_id,
                role: row.get(8)?,
                member_index: row.get(9)?,
                confidence: row.get(10)?,
            });
        }
        Ok(scopes)
    }

    pub fn edges(
        &self,
        scopes: &[LinuxTopologyScopeSummaryDto],
    ) -> DbResult<Vec<LinuxTopologyEdgeSummaryDto>> {
        let ids = scopes.iter().map(|scope| &scope.id).collect::<Vec<_>>();
        let selected = serde_json::to_string(&ids).map_err(|e| DbError::System(e.to_string()))?;
        let mut statement = self.conn.prepare(
            "WITH selected(id) AS (SELECT value FROM json_each(?1))
             SELECT source_scope_id, target_scope_id, edge_kind, confidence, provenance_json
             FROM linux_topology_edges
             WHERE source_scope_id IN selected AND target_scope_id IN selected
             ORDER BY source_scope_id, target_scope_id, edge_kind",
        )?;
        let rows = statement.query_map([selected], |row| {
            Ok(LinuxTopologyEdgeSummaryDto {
                source_scope_id: row.get(0)?,
                target_scope_id: row.get(1)?,
                kind: row.get(2)?,
                confidence: row.get(3)?,
                provenance: row.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}
