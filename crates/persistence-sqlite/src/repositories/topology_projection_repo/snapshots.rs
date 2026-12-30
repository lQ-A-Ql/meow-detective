use domain::investigation::{
    ClusterMember, ClusterSnapshot, JudgmentDecision, JudgmentEvent, TopologyJudgment,
};
use rusqlite::{params, OptionalExtension};

use super::TopologyProjectionRepo;
use crate::repositories::{AuditAction, AuditRepo, LinuxTopologyScopeRecord};
use crate::{CaseAccessMode, CaseWriteMode, DbError, DbResult};

impl<M: CaseWriteMode> TopologyProjectionRepo<'_, M> {
    pub(crate) fn affected_scopes(&self, source: &str) -> DbResult<Vec<LinuxTopologyScopeRecord>> {
        let mut query = self.conn.prepare_cached(
            "WITH RECURSIVE affected(id) AS (
                 SELECT ?1 UNION SELECT i.derived_source_id FROM structure_view_inputs i
                 JOIN affected a ON i.parent_source_id=a.id
             )
             SELECT s.id,s.case_id,s.scope_kind,s.name,s.identity_state,s.identity_fingerprint,
                    s.status,s.evidence_completeness,s.diagnostics_json
             FROM linux_topology_scopes s JOIN topology_snapshot_heads h ON h.scope_id=s.id
             JOIN topology_snapshots t ON t.id=h.snapshot_id
             WHERE EXISTS (SELECT 1 FROM linux_topology_memberships m
                 WHERE m.scope_id=s.id AND m.data_source_id IN affected)
             OR EXISTS (SELECT 1 FROM json_each(t.relations) e
                 JOIN storage_version_publications p ON p.version_id=json_extract(e.value,'$.storageVersion')
                 WHERE p.source_id IN affected)",
        )?;
        let rows = query.query_map([source], scope_record)?;
        rows.collect::<Result<_, _>>().map_err(Into::into)
    }

    pub fn refresh_storage_relations(&self, case: &str, sources: &[&str]) -> DbResult<()> {
        let mut query = self.conn.prepare_cached(
            "SELECT DISTINCT s.id,s.case_id,s.scope_kind,s.name,s.identity_state,s.identity_fingerprint,
                    s.status,s.evidence_completeness,s.diagnostics_json
             FROM linux_topology_scopes s JOIN linux_topology_memberships m ON m.scope_id=s.id
             WHERE s.case_id=?1 AND EXISTS (
               SELECT 1 FROM json_each(m.provenance_json,'$.relations') e
               JOIN storage_version_publications p ON p.source_id IN (SELECT value FROM json_each(?2))
               JOIN storage_object_versions v ON v.id=p.version_id AND v.case_id=s.case_id
               JOIN storage_objects o ON o.id=v.storage_object_id
               LEFT JOIN ceph_rbd_derived_lineage r ON r.derived_data_source_id=p.source_id
               LEFT JOIN ceph_fs_derived_lineage f ON f.derived_data_source_id=p.source_id
               WHERE CASE json_extract(e.value,'$.storage.kind')
                 WHEN 'published_source' THEN p.source_id=json_extract(e.value,'$.storage.id')
                 WHEN 'rbd' THEN r.image_name=json_extract(e.value,'$.storage.image')
                 WHEN 'ceph_fs' THEN f.filesystem_name=json_extract(e.value,'$.storage.name')
                 WHEN 'logical_volume' THEN o.object_kind='logical_volume' AND
                    replace(json_extract(o.provenance_json,'$.lvUuid'),'-','')=
                    replace(json_extract(e.value,'$.storage.lv'),'-','')
               END
             )",
        )?;
        let ids = serde_json::to_string(sources).map_err(|e| DbError::System(e.to_string()))?;
        let scopes = query.query_map(params![case, ids], scope_record)?;
        for scope in scopes {
            self.snapshot_scope(&scope?)?;
        }
        Ok(())
    }

    pub fn snapshot_scope(&self, scope: &LinuxTopologyScopeRecord) -> DbResult<()> {
        if !matches!(scope.scope_kind.as_str(), "pve" | "ceph" | "kubernetes") {
            return Ok(());
        }
        let mut statement = self.conn.prepare_cached(
            "SELECT m.data_source_id,r.revision,m.role,m.confidence,
                    json_extract(m.provenance_json,'$.assertionVersionId'),
                    json_extract(m.provenance_json,'$.relations')
             FROM linux_topology_memberships m
             JOIN source_revisions r ON r.case_id=?1 AND r.source_id=m.data_source_id
                AND r.revision=json_extract(m.provenance_json,'$.sourceRevision.revision')
             WHERE m.scope_id=?2 AND r.revision=(SELECT MAX(revision) FROM source_revisions
                 WHERE source_id=r.source_id AND case_id=?1)
             AND NOT EXISTS (SELECT 1 FROM storage_invalid_views v
                 WHERE v.case_id=?1 AND v.source_id=m.data_source_id)
             ORDER BY m.data_source_id,m.role",
        )?;
        let (members, observations): (Vec<_>, Vec<_>) = statement
            .query_map(params![scope.case_id, scope.id], |row| {
                Ok((
                    ClusterMember {
                        source_id: row.get(0)?,
                        revision: row.get(1)?,
                        role: row.get(2)?,
                        confidence: row.get(3)?,
                        evidence_id: row.get(4)?,
                    },
                    row.get::<_, Option<String>>(5)?,
                ))
            })?
            .collect::<Result<_, _>>()?;
        if members.is_empty() {
            self.conn.execute(
                "DELETE FROM topology_snapshot_heads WHERE case_id=?1 AND scope_id=?2",
                params![scope.case_id, scope.id],
            )?;
            return Ok(());
        }
        let relations = self.snapshot_relations(scope, &members, observations)?;
        let id = domain::structure::canonical_identity(
            "topology-snapshot-v2",
            &(
                &scope.case_id,
                &scope.id,
                &scope.scope_kind,
                &members,
                &relations,
            ),
        )
        .map_err(|error| DbError::System(error.to_string()))?;
        self.conn.execute(
            "INSERT INTO topology_snapshots(id,case_id,scope_id,kind,name,members,relations)
             VALUES (?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(id) DO NOTHING",
            params![
                id,
                scope.case_id,
                scope.id,
                scope.scope_kind,
                scope.name,
                serde_json::to_string(&members)
                    .map_err(|error| DbError::System(error.to_string()))?,
                serde_json::to_string(&relations)
                    .map_err(|error| DbError::System(error.to_string()))?
            ],
        )?;
        self.conn.execute(
            "INSERT INTO topology_snapshot_heads(case_id,scope_id,snapshot_id) VALUES (?1,?2,?3)
             ON CONFLICT(case_id,scope_id) DO UPDATE SET snapshot_id=excluded.snapshot_id
             WHERE snapshot_id<>excluded.snapshot_id",
            params![scope.case_id, scope.id, id],
        )?;
        Ok(())
    }

    pub fn record_judgment(&self, case: &str, judgment: &TopologyJudgment) -> DbResult<u64> {
        let tx = crate::atomic::AtomicWrite::new(self.conn)?;
        let decision = match judgment.decision {
            JudgmentDecision::Confirm => "confirm",
            JudgmentDecision::Reject => "reject",
            JudgmentDecision::Revoke => "revoke",
            JudgmentDecision::Dismiss => "dismiss",
        };
        let sequence = tx
            .query_row(
                "INSERT INTO topology_judgments(case_id,scope_id,snapshot_id,source_id,
                      role,decision,actor,reason,previous_event,target_id,valid_from,valid_until)
                 SELECT h.case_id,h.scope_id,h.snapshot_id,?3,?4,?5,?6,?7,?8,?9,?10,?11
                 FROM topology_snapshot_heads h
                 WHERE h.case_id=?1 AND h.snapshot_id=?2
                  AND (?5<>'revoke' OR EXISTS(SELECT 1 FROM topology_judgments j
                       WHERE j.sequence=?8 AND j.snapshot_id=?2 AND j.decision IN ('confirm','reject')))
                  AND ?8 IS (SELECT sequence FROM topology_current_judgments j
                       WHERE j.case_id=?1 AND j.scope_id=h.scope_id AND j.current_id=?2
                         AND j.source_id=?3 AND j.role=?4 AND j.target_id=?9)
                 RETURNING sequence",
                params![
                    case,
                    judgment.snapshot_id,
                    judgment.source_id,
                    judgment.role,
                    decision,
                    judgment.actor,
                    judgment.reason,
                    judgment.previous_event,
                    judgment.target_id,
                    judgment.valid_from,
                    judgment.valid_until,
                ],
                |row| row.get::<_, u64>(0),
            )
            .optional()?
            .ok_or(DbError::SourceRevisionChanged)?;
        let digest = domain::structure::canonical_blake3(
            "topology-judgment-v1",
            &(case, sequence, judgment),
        )
        .map_err(|error| DbError::System(error.to_string()))?;
        AuditRepo::<M>::from_conn(&tx).log_in_transaction_raw(
            &tx,
            Some(case),
            &judgment.actor,
            &AuditAction::TopologyJudgment,
            Some(&judgment.snapshot_id),
            &serde_json::json!({"event": sequence, "digest": digest}).to_string(),
        )?;
        tx.commit()?;
        Ok(sequence)
    }
}

fn scope_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<LinuxTopologyScopeRecord> {
    Ok(LinuxTopologyScopeRecord {
        id: row.get(0)?,
        case_id: row.get(1)?,
        scope_kind: row.get(2)?,
        name: row.get(3)?,
        identity_state: row.get(4)?,
        identity_fingerprint: row.get(5)?,
        status: row.get(6)?,
        evidence_completeness: row.get(7)?,
        diagnostics_json: row.get(8)?,
    })
}

impl<M: CaseAccessMode> TopologyProjectionRepo<'_, M> {
    pub fn list_snapshots(
        &self,
        case: &str,
        before: Option<u64>,
        history: bool,
    ) -> DbResult<Vec<ClusterSnapshot>> {
        let mut query = self.conn.prepare(
            "SELECT s.sequence,s.id,s.scope_id,s.kind,s.name,s.members,h.snapshot_id IS s.id,
                (SELECT COUNT(*) FROM topology_snapshots other
                 WHERE other.case_id=s.case_id AND other.scope_id=s.scope_id
                   AND other.id IS NOT h.snapshot_id),s.relations
             FROM topology_snapshots s LEFT JOIN topology_snapshot_heads h
                ON h.case_id=s.case_id AND h.scope_id=s.scope_id
             WHERE s.case_id=?1 AND (?2 IS NULL OR s.sequence<?2) AND (?3 OR h.snapshot_id=s.id)
             ORDER BY s.sequence DESC LIMIT 65",
        )?;
        let mut rows = query.query(params![case, before, history])?;
        let mut snapshots = Vec::new();
        while let Some(row) = rows.next()? {
            let id: String = row.get(1)?;
            let scope_id: String = row.get(2)?;
            let current = row.get(6)?;
            let judgments = self.judgments(case, &scope_id, &id, current)?;
            snapshots.push(ClusterSnapshot {
                sequence: row.get(0)?,
                id,
                scope_id,
                kind: row.get(3)?,
                name: row.get(4)?,
                members: serde_json::from_str(&row.get::<_, String>(5)?)
                    .map_err(|error| DbError::System(error.to_string()))?,
                current,
                history_count: row.get(7)?,
                relations: serde_json::from_str(&row.get::<_, String>(8)?)
                    .map_err(|error| DbError::System(error.to_string()))?,
                judgments,
            });
        }
        Ok(snapshots)
    }

    fn judgments(
        &self,
        case: &str,
        scope: &str,
        snapshot: &str,
        current: bool,
    ) -> DbResult<Vec<JudgmentEvent>> {
        let mut query = self.conn.prepare_cached(
            "SELECT sequence,recorded_at,snapshot_id,source_id,role,decision,actor,reason,previous_event,
                    target_id,valid_from,valid_until
             FROM topology_judgments WHERE sequence IN (
                SELECT sequence FROM topology_current_judgments
                WHERE ?4 AND case_id=?1 AND scope_id=?2 AND current_id=?3
                UNION ALL
                SELECT MAX(sequence) FROM topology_judgments
                WHERE NOT ?4 AND case_id=?1 AND scope_id=?2 AND snapshot_id=?3
                GROUP BY source_id,target_id,role
             ) ORDER BY sequence DESC",
        )?;
        let rows = query.query_map(params![case, scope, snapshot, current], |row| {
            Ok(JudgmentEvent {
                sequence: row.get(0)?,
                recorded_at: row.get(1)?,
                judgment: TopologyJudgment {
                    snapshot_id: row.get(2)?,
                    source_id: row.get(3)?,
                    role: row.get(4)?,
                    decision: match row.get::<_, String>(5)?.as_str() {
                        "confirm" => JudgmentDecision::Confirm,
                        "reject" => JudgmentDecision::Reject,
                        "revoke" => JudgmentDecision::Revoke,
                        "dismiss" => JudgmentDecision::Dismiss,
                        _ => return Err(rusqlite::Error::InvalidQuery),
                    },
                    actor: row.get(6)?,
                    reason: row.get(7)?,
                    previous_event: row.get(8)?,
                    target_id: row.get(9)?,
                    valid_from: row.get(10)?,
                    valid_until: row.get(11)?,
                },
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }
}
