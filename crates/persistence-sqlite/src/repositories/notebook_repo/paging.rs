use super::NotebookRepo;
use crate::{connection::DbResult, sql_builder::ClauseBuilder};
use domain::notebook::NotebookPageKey;

pub(super) fn apply_after(
    builder: &mut ClauseBuilder,
    after: Option<&NotebookPageKey>,
    column: &str,
) {
    if let Some(after) = after {
        let position = builder.next_param();
        builder.push_raw(
            format!("({column}, id) < (?{position}, ?{})", position + 1),
            vec![after.timestamp.clone(), after.id.clone()],
        );
    }
}

impl<M: crate::CaseAccessMode> NotebookRepo<'_, M> {
    pub fn entries_revision(&self, case_id: &str) -> DbResult<u64> {
        self.conn
            .query_row(
                "SELECT entries_revision FROM notebook_query_revisions WHERE case_id=?1",
                [case_id],
                |row| row.get(0),
            )
            .map_err(Into::into)
    }

    pub(crate) fn steps_revision(&self, case_id: &str) -> DbResult<u64> {
        self.conn
            .query_row(
                "SELECT steps_revision FROM notebook_query_revisions WHERE case_id=?1",
                [case_id],
                |row| row.get(0),
            )
            .map_err(Into::into)
    }
}
