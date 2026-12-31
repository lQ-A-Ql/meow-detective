use super::{json_error, SourceRevisionRepo};
use crate::{CaseAccessMode, DbError, DbResult};
use domain::{
    structure::{SourceCaptureRef, SourceRevisionContent, SourceRevisionRef},
    CaseId,
};
use rusqlite::{params, OptionalExtension};

const READY_CAPTURES: &str = "SELECT s.id, r.revision, r.content_json
    FROM data_sources s LEFT JOIN source_revisions r
      ON r.source_id=s.id AND r.revision=(SELECT MAX(revision) FROM source_revisions WHERE source_id=s.id)
    WHERE s.case_id=?1 AND s.import_state='ready'";

fn capture(
    case: &str,
    source: String,
    revision: u64,
    content: String,
) -> DbResult<SourceCaptureRef> {
    let content: SourceRevisionContent = serde_json::from_str(&content).map_err(json_error)?;
    SourceCaptureRef::new(
        SourceRevisionRef {
            case_id: case.into(),
            source_id: source,
            revision,
        },
        content.acquisition_id,
    )
    .map_err(|error| DbError::System(error.to_string()))
}

impl<M: CaseAccessMode> SourceRevisionRepo<'_, M> {
    pub fn ready_captures(&self, case: &CaseId) -> DbResult<Vec<SourceCaptureRef>> {
        let mut statement = self.conn.prepare_cached(&format!(
            "{READY_CAPTURES} ORDER BY s.imported_at DESC, s.name ASC"
        ))?;
        let mut rows = statement.query([&case.0])?;
        let mut captures = Vec::new();
        while let Some(row) = rows.next()? {
            captures.push(capture(&case.0, row.get(0)?, row.get(1)?, row.get(2)?)?);
        }
        Ok(captures)
    }

    pub fn is_ready_capture(&self, expected: &SourceCaptureRef) -> DbResult<bool> {
        let revision = &expected.source;
        let mut statement = self
            .conn
            .prepare_cached(&format!("{READY_CAPTURES} AND s.id=?2"))?;
        let current = statement
            .query_row(params![revision.case_id, revision.source_id], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .optional()?;
        let Some((id, version, content)) = current else {
            return Ok(false);
        };
        Ok(capture(&revision.case_id, id, version, content)? == *expected)
    }
}
