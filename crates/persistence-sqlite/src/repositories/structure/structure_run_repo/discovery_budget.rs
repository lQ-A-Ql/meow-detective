use domain::structure::{InputSetRevision, ResourceKind, RunKey, RunOwner};
use domain::structure_query::DiscoveryUsage;
use rusqlite::{params, OptionalExtension};

use super::{DbError, StructureRunRepo};
use crate::{repositories::SourceRevisionRepo, DbResult};

const STEPS: u64 = 16_384;
const VIEWS: u64 = 4_096;
const CHILDREN: u64 = 256;

impl<M: crate::CaseAccessMode> StructureRunRepo<'_, M> {
    pub fn discovery_usage(&self, key: &RunKey) -> DbResult<Option<DiscoveryUsage>> {
        self.conn
            .prepare_cached(
                "SELECT steps,
                    (SELECT COUNT(*) FROM storage_discovery_views WHERE case_id=?1 AND run_id=?2),
                    (SELECT COALESCE(MAX(children),0) FROM (
                        SELECT COUNT(*) AS children FROM storage_discovery_children
                        WHERE case_id=?1 AND run_id=?2 GROUP BY source_id,revision
                    ))
                 FROM storage_discovery_budget WHERE case_id=?1 AND run_id=?2",
            )?
            .query_row(params![key.case_id, key.run_id], |row| {
                Ok(DiscoveryUsage {
                    steps: row.get(0)?,
                    step_limit: STEPS,
                    views: row.get(1)?,
                    view_limit: VIEWS,
                    max_children: row.get(2)?,
                    child_limit: CHILDREN,
                })
            })
            .optional()
            .map_err(Into::into)
    }
}

impl<M: crate::CaseWriteMode> StructureRunRepo<'_, M> {
    pub fn admit_discovery(
        &self,
        owner: &RunOwner,
        output: Option<(&str, &InputSetRevision)>,
    ) -> DbResult<()> {
        let tx = crate::atomic::AtomicWrite::new(self.conn)?;
        let case = &owner.key.case_id;
        let run = &owner.key.run_id;
        let charged = tx.execute(
            "INSERT INTO storage_discovery_budget(case_id,run_id,steps)
             SELECT case_id,run_id,1 FROM structure_runs
             WHERE case_id=?1 AND run_id=?2 AND current_attempt_id=?3 AND owner_id=?4
                AND state='running'
             ON CONFLICT(case_id,run_id) DO UPDATE SET steps=steps+1 WHERE steps<?5",
            params![case, run, owner.attempt_id, owner.owner_id, STEPS],
        )?;
        if charged == 0 {
            if !self.owner_is_running(owner)? {
                return Err(DbError::System("discovery owner changed".into()));
            }
            return Err(limit(ResourceKind::DiscoverySteps, STEPS));
        }
        if let Some((view, revision)) = output {
            let added = tx.execute(
                "INSERT INTO storage_discovery_views VALUES (?1,?2,?3) ON CONFLICT DO NOTHING",
                params![case, run, view],
            )?;
            if added > 0 {
                let count: u64 = tx.query_row(
                    "SELECT COUNT(*) FROM storage_discovery_views WHERE case_id=?1 AND run_id=?2",
                    [case, run],
                    |row| row.get(0),
                )?;
                if count > VIEWS {
                    return Err(limit(ResourceKind::DerivedViews, VIEWS));
                }
                let revisions = SourceRevisionRepo::<M>::from_conn(&tx);
                for member in revision.members() {
                    let source = &member.capture.source;
                    if source.case_id != *case {
                        return Err(DbError::SourceRevisionChanged);
                    }
                    revisions.require_child_depth(source)?;
                    let count: u64 = tx.query_row(
                        "SELECT COUNT(*) FROM storage_discovery_children
                         WHERE case_id=?1 AND run_id=?2 AND source_id=?3 AND revision=?4",
                        params![case, run, source.source_id, source.revision],
                        |row| row.get(0),
                    )?;
                    if count >= CHILDREN {
                        return Err(limit(ResourceKind::ChildViews, CHILDREN));
                    }
                    tx.execute(
                        "INSERT INTO storage_discovery_children VALUES (?1,?2,?3,?4,?5)",
                        params![case, run, source.source_id, source.revision, view],
                    )?;
                }
            }
        }
        tx.commit()
    }
}

fn limit(resource: ResourceKind, limit: u64) -> DbError {
    DbError::SourceDependencyLimit {
        resource,
        required: limit + 1,
        limit,
    }
}
