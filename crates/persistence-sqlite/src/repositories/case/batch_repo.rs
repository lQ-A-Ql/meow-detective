use crate::connection::DbResult;
use rusqlite::Connection;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BatchJobStatusCounts {
    pub active_jobs: u32,
    pub completed_jobs: u32,
    pub failed_jobs: u32,
    pub queued_jobs: u32,
    pub total_jobs: u32,
}

pub struct BatchRepo<'a, M: crate::CaseAccessMode = crate::ReadOnly> {
    conn: &'a Connection,
    mode: std::marker::PhantomData<M>,
}

impl<'a, M: crate::CaseAccessMode> BatchRepo<'a, M> {
    pub fn new(session: &'a (impl crate::CaseReadAccess<Mode = M> + ?Sized)) -> Self {
        Self::from_conn(crate::session::read_conn(session))
    }

    pub(crate) fn from_conn(conn: &'a Connection) -> Self {
        Self {
            conn,
            mode: std::marker::PhantomData,
        }
    }

    pub fn count_jobs_by_status(&self, case_id: &str) -> DbResult<BatchJobStatusCounts> {
        self.conn
            .query_row(
                "SELECT
                 COALESCE(SUM(CASE WHEN status IN ('running', 'starting') THEN 1 ELSE 0 END), 0),
                 COALESCE(SUM(CASE WHEN status = 'completed' THEN 1 ELSE 0 END), 0),
                 COALESCE(SUM(CASE WHEN status = 'failed' THEN 1 ELSE 0 END), 0),
                 COALESCE(SUM(CASE WHEN status = 'queued' THEN 1 ELSE 0 END), 0),
                 COUNT(*)
             FROM batch_jobs WHERE case_id = ?1",
                [case_id],
                |row| {
                    Ok(BatchJobStatusCounts {
                        active_jobs: row.get(0)?,
                        completed_jobs: row.get(1)?,
                        failed_jobs: row.get(2)?,
                        queued_jobs: row.get(3)?,
                        total_jobs: row.get(4)?,
                    })
                },
            )
            .map_err(Into::into)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/repositories/batch_repo.rs"]
mod tests;
