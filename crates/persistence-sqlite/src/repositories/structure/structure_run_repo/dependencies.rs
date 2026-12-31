use std::collections::BTreeSet;

use domain::structure::{RunKey, RunOwner};
use rusqlite::params;

use super::{storage, RunActivityRegistration, RunRepoError, RunRepoResult, StructureRunRepo};

impl<M: crate::CaseAccessMode> StructureRunRepo<'_, M> {
    pub fn dependencies(&self, key: &RunKey, work_key: &str) -> RunRepoResult<BTreeSet<String>> {
        key.validate()?;
        storage::label(work_key)?;
        let mut statement = self.conn.prepare(
            "SELECT dependency_key FROM structure_run_activity_dependencies
             WHERE case_id=?1 AND run_id=?2 AND work_key=?3 ORDER BY dependency_key LIMIT ?4",
        )?;
        let dependencies = statement
            .query_map(
                params![
                    key.case_id,
                    key.run_id,
                    work_key,
                    storage::MAX_DEPENDENCIES as u32 + 1
                ],
                |row| row.get(0),
            )?
            .collect::<Result<BTreeSet<_>, _>>()?;
        if dependencies.len() > storage::MAX_DEPENDENCIES {
            return Err(RunRepoError::Limit("activity dependencies"));
        }
        Ok(dependencies)
    }

    pub(super) fn store_dependencies(
        &self,
        owner: &RunOwner,
        registration: &RunActivityRegistration,
    ) -> RunRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        for dependency in &registration.dependencies {
            self.conn.execute(
                "INSERT INTO structure_run_activity_dependencies(
                    case_id,run_id,work_key,dependency_key
                 ) VALUES (?1,?2,?3,?4)",
                params![
                    owner.key.case_id,
                    owner.key.run_id,
                    registration.activity.work_key,
                    dependency,
                ],
            )?;
        }
        self.require_acyclic(&owner.key, &registration.activity.work_key)
    }

    pub(super) fn require_dependency_links(
        &self,
        owner: &RunOwner,
        registration: &RunActivityRegistration,
    ) -> RunRepoResult<()> {
        for dependency in &registration.dependencies {
            self.require_activity_link(owner, dependency)?;
        }
        Ok(())
    }

    pub(super) fn require_dependencies_succeeded(
        &self,
        owner: &RunOwner,
        work_key: &str,
    ) -> RunRepoResult<()> {
        let incomplete: bool = self.conn.query_row(
            "SELECT EXISTS (
                SELECT 1 FROM structure_run_activity_dependencies AS dependency
                LEFT JOIN structure_run_activity_links AS link ON link.case_id=dependency.case_id
                    AND link.run_id=dependency.run_id AND link.work_key=dependency.dependency_key
                    AND link.attempt_id=?3
                LEFT JOIN structure_activities AS activity ON activity.case_id=link.case_id
                    AND activity.run_id=link.activity_run_id AND activity.work_key=link.work_key
                WHERE dependency.case_id=?1 AND dependency.run_id=?2 AND dependency.work_key=?4
                    AND (activity.state IS NULL OR activity.state<>'succeeded')
             )",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                work_key
            ],
            |row| row.get(0),
        )?;
        if incomplete {
            return Err(RunRepoError::Invalid(
                "required activity dependency is not successful",
            ));
        }
        Ok(())
    }

    fn require_acyclic(&self, key: &RunKey, work_key: &str) -> RunRepoResult<()> {
        let (count, contains_root): (u32, bool) = self.conn.query_row(
            "WITH RECURSIVE ancestors(work_key) AS (
                SELECT dependency_key FROM structure_run_activity_dependencies
                WHERE case_id=?1 AND run_id=?2 AND work_key=?3
                UNION
                SELECT dependency.dependency_key FROM structure_run_activity_dependencies AS dependency
                JOIN ancestors ON ancestors.work_key=dependency.work_key
                WHERE dependency.case_id=?1 AND dependency.run_id=?2 LIMIT ?4
             ) SELECT COUNT(*), COALESCE(MAX(work_key=?3),0) FROM ancestors",
            params![
                key.case_id, key.run_id, work_key, storage::MAX_DEPENDENCY_CLOSURE as u32 + 1,
            ],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        if count as usize > storage::MAX_DEPENDENCY_CLOSURE {
            return Err(RunRepoError::Limit("activity dependency closure"));
        }
        if contains_root {
            return Err(RunRepoError::DependencyCycle);
        }
        Ok(())
    }
}
