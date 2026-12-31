use domain::structure::RunOwner;
use rusqlite::params;

use super::{RunRepoResult, StructureRunRepo};

impl<M: crate::CaseAccessMode> StructureRunRepo<'_, M> {
    pub fn activity_counts(&self, owner: &RunOwner) -> RunRepoResult<(u64, u64)> {
        self.conn.query_row(
            "SELECT COUNT(*),
                COALESCE(SUM(activity.state IN ('failed','blocked','cancelled')),0)
             FROM structure_run_activity_links AS link
             JOIN structure_activities AS activity ON activity.case_id=link.case_id
                AND activity.run_id=link.activity_run_id AND activity.work_key=link.work_key
             JOIN structure_run_activity_definitions AS definition ON definition.case_id=link.case_id
                AND definition.run_id=link.run_id AND definition.work_key=link.work_key
             WHERE link.case_id=?1 AND link.run_id=?2 AND link.attempt_id=?3
                AND json_type(definition.definition_json,'$.kind') IS NULL
                AND EXISTS(SELECT 1 FROM structure_run_selection_members AS selection
                    WHERE selection.case_id=link.case_id AND selection.run_id=link.run_id
                        AND selection.attempt_id=link.attempt_id AND selection.member_kind='work'
                        AND selection.member_id=link.work_key)",
            params![owner.key.case_id, owner.key.run_id, owner.attempt_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        ).map_err(Into::into)
    }
}
