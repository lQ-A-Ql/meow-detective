use rusqlite::params;

use super::TopologyProjectionRepo;
use crate::{CaseWriteMode, DbResult};

impl<M: CaseWriteMode> TopologyProjectionRepo<'_, M> {
    pub fn cleanup_source(
        &self,
        case_id: &str,
        source_id: &str,
        projection_id: &str,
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
        Ok(())
    }
}
