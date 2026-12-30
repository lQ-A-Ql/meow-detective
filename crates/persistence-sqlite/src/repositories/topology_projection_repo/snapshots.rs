use domain::investigation::{
    ClusterMember, ClusterSnapshot, JudgmentDecision, JudgmentEvent, TopologyJudgment,
};
use rusqlite::{params, OptionalExtension};

use super::TopologyProjectionRepo;
use crate::repositories::{AuditAction, AuditRepo, LinuxTopologyScopeRecord};
use crate::{CaseAccessMode, CaseWriteMode, DbError, DbResult};

impl<M: CaseWriteMode> TopologyProjectionRepo<'_, M> {
    pub fn snapshot_scope(&self, scope: &LinuxTopologyScopeRecord) -> DbResult<()> {
        if !matches!(scope.scope_kind.as_str(), "pve" | "ceph" | "kubernetes") {
            return Ok(());
        }
        let mut statement = self.conn.prepare_cached(
            "SELECT m.data_source_id,r.revision,m.role,m.confidence,
                    json_extract(m.provenance_json,'$.assertionVersionId')
             FROM linux_topology_memberships m
             JOIN source_revisions r ON r.case_id=?1 AND r.source_id=m.data_source_id
                AND r.revision=json_extract(m.provenance_json,'$.sourceRevision.revision')
             WHERE m.scope_id=?2 AND r.revision=(SELECT MAX(revision) FROM source_revisions WHERE source_id=r.source_id)
             ORDER BY m.data_source_id,m.role",
        )?;
        let members = statement
            .query_map(params![scope.case_id, scope.id], |row| {
                Ok(ClusterMember {
                    source_id: row.get(0)?,
                    revision: row.get(1)?,
                    role: row.get(2)?,
                    confidence: row.get(3)?,
                    evidence_id: row.get(4)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        if members.is_empty() {
            return Ok(());
        }
        let id = domain::structure::canonical_identity(
            "topology-snapshot-v1",
            &(&scope.case_id, &scope.id, &scope.scope_kind, &members),
        )
        .map_err(|error| DbError::System(error.to_string()))?;
        self.conn.execute(
            "INSERT INTO topology_snapshots(id,case_id,scope_id,kind,name,members)
             VALUES (?1,?2,?3,?4,?5,?6) ON CONFLICT(id) DO NOTHING",
            params![
                id,
                scope.case_id,
                scope.id,
                scope.scope_kind,
                scope.name,
                serde_json::to_string(&members)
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
        };
        let sequence = tx
            .query_row(
                "INSERT INTO topology_judgments(case_id,scope_id,snapshot_id,source_id,
                      role,decision,actor,reason,previous_event)
                 SELECT h.case_id,h.scope_id,h.snapshot_id,?3,?4,?5,?6,?7,?8
                 FROM topology_snapshot_heads h
                 WHERE h.case_id=?1 AND h.snapshot_id=?2
                  AND (?5<>'revoke' OR EXISTS(SELECT 1 FROM topology_judgments j
                       WHERE j.sequence=?8 AND j.snapshot_id=?2 AND j.decision<>'revoke'))
                  AND ?8 IS (SELECT sequence FROM topology_current_judgments j
                       WHERE j.case_id=?1 AND j.scope_id=h.scope_id AND j.target_id=?2
                         AND j.source_id=?3 AND j.role=?4)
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
                   AND other.id IS NOT h.snapshot_id)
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
            "SELECT sequence,recorded_at,snapshot_id,source_id,role,decision,actor,reason,previous_event
             FROM topology_judgments WHERE sequence IN (
                SELECT sequence FROM topology_current_judgments
                WHERE ?4 AND case_id=?1 AND scope_id=?2 AND target_id=?3
                UNION ALL
                SELECT MAX(sequence) FROM topology_judgments
                WHERE NOT ?4 AND case_id=?1 AND scope_id=?2 AND snapshot_id=?3
                GROUP BY source_id,role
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
                        _ => return Err(rusqlite::Error::InvalidQuery),
                    },
                    actor: row.get(6)?,
                    reason: row.get(7)?,
                    previous_event: row.get(8)?,
                },
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }
}
