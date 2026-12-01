use rusqlite::{params, OptionalExtension, Row};

use super::{
    storage, EvidenceLineageRepo, LineageRepoError, LineageRepoResult, ProjectionClaim,
    ProjectionIntent, ProjectionProgress, ProjectionState,
};

const COLUMNS: &str =
    "SELECT case_id,intent_id,assertion_version_id,projection,manifest_sha256,ledger_sequence,
        state,owner_id,attempt_number,lease_until_ms,completed_items,cursor,failure_code
     FROM lineage_projection_intents";

impl EvidenceLineageRepo<'_> {
    pub fn projection_intent(
        &self,
        case_id: &str,
        intent_id: &str,
    ) -> LineageRepoResult<Option<ProjectionIntent>> {
        storage::text(case_id)?;
        storage::text(intent_id)?;
        let raw = self
            .conn
            .query_row(
                &format!("{COLUMNS} WHERE case_id=?1 AND intent_id=?2"),
                params![case_id, intent_id],
                read_raw,
            )
            .optional()?;
        raw.map(parse).transpose()
    }

    pub fn recoverable_projections(
        &self,
        case_id: &str,
        now_ms: u64,
        limit: u16,
    ) -> LineageRepoResult<Vec<ProjectionIntent>> {
        storage::require_case(self.conn, case_id)?;
        storage::number(now_ms)?;
        if !(1..=super::MAX_LINEAGE_PAGE_ROWS).contains(&limit) {
            return Err(LineageRepoError::Limit("projection recovery page"));
        }
        let mut statement = self.conn.prepare(&format!(
            "{COLUMNS} WHERE case_id=?1 AND
                (state IN ('pending','failed') OR (state='running' AND lease_until_ms<=?2))
             ORDER BY ledger_sequence,intent_id LIMIT ?3",
        ))?;
        let raws = statement
            .query_map(params![case_id, now_ms, limit], read_raw)?
            .collect::<Result<Vec<_>, _>>()?;
        raws.into_iter().map(parse).collect()
    }
}

struct RawIntent {
    intent: ProjectionIntent,
    owner: Option<String>,
    attempt: u32,
    state: String,
}

fn read_raw(row: &Row<'_>) -> rusqlite::Result<RawIntent> {
    Ok(RawIntent {
        intent: ProjectionIntent {
            case_id: row.get(0)?,
            intent_id: row.get(1)?,
            assertion_version_id: row.get(2)?,
            projection: row.get(3)?,
            manifest_sha256: row.get(4)?,
            ledger_sequence: row.get(5)?,
            state: ProjectionState::Pending,
            claim: None,
            lease_until_ms: row.get(9)?,
            progress: ProjectionProgress {
                completed_items: row.get(10)?,
                cursor: row.get(11)?,
            },
            failure_code: row.get(12)?,
        },
        state: row.get(6)?,
        owner: row.get(7)?,
        attempt: row.get(8)?,
    })
}

fn parse(raw: RawIntent) -> LineageRepoResult<ProjectionIntent> {
    let mut intent = raw.intent;
    intent.state = ProjectionState::parse(&raw.state)?;
    storage::digest(&intent.manifest_sha256)?;
    intent.progress.validate()?;
    intent.claim = raw.owner.map(|owner_id| ProjectionClaim {
        case_id: intent.case_id.clone(),
        intent_id: intent.intent_id.clone(),
        owner_id,
        attempt_number: raw.attempt,
    });
    if let Some(claim) = &intent.claim {
        claim.validate()?;
    }
    Ok(intent)
}
