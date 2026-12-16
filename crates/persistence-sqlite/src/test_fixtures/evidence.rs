//! Named assertions for evidence-boundary regressions.

use crate::{CaseReadAccess, DbResult};
use domain::CaseId;

/// Count explicit evidence-digest assertions scoped to one case.
pub fn explicit_digest_assertion_count(
    session: &(impl CaseReadAccess + ?Sized),
    case_id: &CaseId,
) -> DbResult<u64> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT COUNT(*) FROM provenance_assertion_versions
         WHERE case_id=?1
           AND json_extract(version_json,'$.definition.predicate')='explicit-evidence-digest'",
        [&case_id.0],
        |row| row.get(0),
    )?)
}
