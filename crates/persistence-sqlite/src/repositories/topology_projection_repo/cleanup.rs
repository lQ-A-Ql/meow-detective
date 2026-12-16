use std::collections::BTreeSet;

use rusqlite::params;

use super::TopologyProjectionRepo;
use crate::{CaseWriteMode, DbResult};

impl<M: CaseWriteMode> TopologyProjectionRepo<'_, M> {
    pub fn cleanup_source(
        &self,
        case_id: &str,
        source_id: &str,
        projection_id: &str,
        current_assertion_ids: &BTreeSet<&str>,
    ) -> DbResult<()> {
        let scopes = [
            format!("scope:physical-host:{projection_id}:{source_id}"),
            format!("scope:os:{projection_id}:{source_id}"),
            format!("scope:vm:{projection_id}:{source_id}:"),
            format!("scope:pve:{projection_id}"),
            format!("scope:kubernetes:{projection_id}"),
            format!("scope:ceph:{projection_id}"),
        ];
        self.conn.execute(
            "DELETE FROM linux_topology_edges WHERE confidence='candidate'
             AND json_extract(provenance_json,'$.projection')='native-source-topology'
             AND json_extract(provenance_json,'$.sourceRevision.sourceId')=?1
             AND json_extract(provenance_json,'$.projectionId')=?2",
            params![source_id, projection_id],
        )?;
        for table in ["linux_topology_artifacts", "linux_topology_memberships"] {
            let confidence = if table == "linux_topology_memberships" {
                "AND confidence='candidate'"
            } else {
                ""
            };
            self.conn.execute(
                &format!(
                    "DELETE FROM {table} WHERE data_source_id=?1 {confidence}
                     AND scope_id IN (
                        SELECT id FROM linux_topology_scopes WHERE case_id=?2 AND (
                            id=?3 OR id=?4 OR substr(id,1,length(?5))=?5
                            OR id=?6 OR id=?7 OR id=?8))"
                ),
                params![
                    source_id, case_id, scopes[0], scopes[1], scopes[2], scopes[3], scopes[4],
                    scopes[5]
                ],
            )?;
        }
        self.cleanup_assertions(case_id, source_id, &scopes, current_assertion_ids)
    }

    fn cleanup_assertions(
        &self,
        case_id: &str,
        source_id: &str,
        scopes: &[String; 6],
        current: &BTreeSet<&str>,
    ) -> DbResult<()> {
        let mut statement = self.conn.prepare(
            "SELECT id FROM provenance_assertions
             WHERE case_id=?1 AND source_data_source_id=?2 AND confidence='candidate'
                AND parser='linux.topology_projection' AND subject_domain='environment'
                AND (subject_id=?3 OR subject_id=?4
                    OR substr(subject_id,1,length(?5))=?5
                    OR subject_id=?6 OR subject_id=?7 OR subject_id=?8)",
        )?;
        let ids = statement
            .query_map(
                params![
                    case_id, source_id, scopes[0], scopes[1], scopes[2], scopes[3], scopes[4],
                    scopes[5]
                ],
                |row| row.get::<_, String>(0),
            )?
            .collect::<Result<Vec<_>, _>>()?;
        for id in ids {
            if !current.contains(id.as_str()) {
                self.conn.execute(
                    "DELETE FROM provenance_assertions
                     WHERE id=?1 AND case_id=?2 AND source_data_source_id=?3
                        AND confidence='candidate' AND parser='linux.topology_projection'",
                    params![id, case_id, source_id],
                )?;
            }
        }
        Ok(())
    }
}
