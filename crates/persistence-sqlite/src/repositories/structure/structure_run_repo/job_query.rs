use domain::structure::RunKey;

use super::{storage, RunRecord, RunRepoError, RunRepoResult, StructureRunRepo};

impl<M: crate::CaseAccessMode> StructureRunRepo<'_, M> {
    pub fn find_by_job(&self, job_id: &str) -> RunRepoResult<Option<RunRecord>> {
        storage::label(job_id)?;
        let ids = self
            .conn
            .prepare(
                "SELECT run.case_id,run.run_id FROM structure_runs AS run
                 JOIN jobs AS job ON job.case_id=run.case_id AND job.id=run.job_id
                 WHERE run.job_id=?1 ORDER BY run.run_id LIMIT 2",
            )?
            .query_map([job_id], |row| {
                Ok(RunKey {
                    case_id: row.get(0)?,
                    run_id: row.get(1)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        match ids.as_slice() {
            [] => Ok(None),
            [key] => self.get(key),
            _ => Err(RunRepoError::Conflict(
                "job is associated with multiple runs",
            )),
        }
    }
}
