use domain::structure::SourceRevisionRef;
use rusqlite::{params, OptionalExtension};

use super::TopologyProjectionRepo;
use crate::{
    repositories::{
        linux_topology_artifact_repo::LinuxTopologyArtifactRecord,
        linux_topology_scope_repo::{LinuxTopologyScopeRecord, LinuxTopologyScopeRepo},
    },
    CaseWriteMode, DbResult,
};

impl<M: CaseWriteMode> TopologyProjectionRepo<'_, M> {
    pub fn project_scope(&self, record: &LinuxTopologyScopeRecord) -> DbResult<bool> {
        let existing: Option<(String, String)> = self
            .conn
            .query_row(
                "SELECT case_id,scope_kind FROM linux_topology_scopes WHERE id=?1",
                [&record.id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        match existing {
            None => LinuxTopologyScopeRepo::<M>::from_conn(self.conn).insert(record)?,
            Some((case, kind)) => {
                if case != record.case_id || kind != record.scope_kind {
                    return Ok(false);
                }
                self.conn.execute(
                    "UPDATE linux_topology_scopes SET name=?2,identity_state=?3,
                        identity_fingerprint=?4,status=?5,evidence_completeness=?6,
                        diagnostics_json=?7
                     WHERE id=?1 AND identity_state IN ('unproven','candidate')
                        AND NOT (status='ready' AND ?5<>'ready')",
                    params![
                        record.id,
                        record.name,
                        record.identity_state,
                        record.identity_fingerprint,
                        record.status,
                        record.evidence_completeness,
                        record.diagnostics_json
                    ],
                )?;
            }
        }
        Ok(true)
    }

    pub fn upsert_artifact(&self, record: &LinuxTopologyArtifactRecord) -> DbResult<()> {
        self.conn.execute(
            "INSERT INTO linux_topology_artifacts (
                scope_id,data_source_id,file_id,layer,artifact_kind,parser,
                status,diagnostics_json,content_digest
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
             ON CONFLICT(scope_id,data_source_id,artifact_kind,file_id) DO UPDATE SET
                layer=excluded.layer,parser=excluded.parser,status=excluded.status,
                diagnostics_json=excluded.diagnostics_json,content_digest=excluded.content_digest",
            params![
                record.scope_id,
                record.data_source_id,
                record.file_id,
                record.layer,
                record.artifact_kind,
                record.parser,
                record.status,
                record.diagnostics_json,
                record.content_digest
            ],
        )?;
        Ok(())
    }

    pub fn project_source_environment(
        &self,
        source: &SourceRevisionRef,
        provenance_json: &str,
    ) -> DbResult<bool> {
        let changed = self.conn.execute(
            "INSERT INTO environment_objects (
                id,case_id,object_kind,name,identity_state,status,provenance_json
             ) SELECT ?1,case_id,'os_instance',name,'candidate','ready',?4
               FROM data_sources WHERE id=?2 AND case_id=?3
             ON CONFLICT(id) DO UPDATE SET name=excluded.name,
                provenance_json=excluded.provenance_json
             WHERE environment_objects.case_id=excluded.case_id
                AND environment_objects.object_kind=excluded.object_kind",
            params![
                format!("source:{}@{}", source.source_id, source.revision),
                source.source_id,
                source.case_id,
                provenance_json
            ],
        )?;
        Ok(changed == 1)
    }
}
