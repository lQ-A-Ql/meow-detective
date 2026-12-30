use rusqlite::params;

use super::TopologyProjectionRepo;
use crate::{CaseWriteMode, DbResult};

impl<M: CaseWriteMode> TopologyProjectionRepo<'_, M> {
    pub fn cleanup_source(&self, case_id: &str, source_id: &str) -> DbResult<()> {
        self.conn.execute(
            "DELETE FROM linux_topology_edges WHERE confidence='candidate'
             AND json_extract(provenance_json,'$.projection')='native-source-topology'
             AND json_extract(provenance_json,'$.sourceRevision.sourceId')=?1
             AND json_extract(provenance_json,'$.sourceRevision.caseId')=?2",
            params![source_id, case_id],
        )?;
        self.conn.execute(
            "DELETE FROM linux_topology_artifacts WHERE data_source_id=?1
             AND parser='kubernetes-path-detector' AND scope_id IN (
                 SELECT scope_id FROM linux_topology_memberships
                 WHERE data_source_id=?1 AND json_extract(provenance_json,'$.projection')='native-source-topology'
                 AND json_extract(provenance_json,'$.sourceRevision.caseId')=?2)",
            params![source_id, case_id],
        )?;
        self.conn.execute(
            "DELETE FROM linux_topology_memberships WHERE data_source_id=?1 AND confidence='candidate'
             AND json_extract(provenance_json,'$.projection')='native-source-topology'
             AND json_extract(provenance_json,'$.sourceRevision.caseId')=?2",
            params![source_id, case_id],
        )?;
        Ok(())
    }
}
