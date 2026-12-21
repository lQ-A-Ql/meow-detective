use domain::{
    evidence_lineage::LineageSnapshot,
    structure::{canonical_identity_digest, RunKey},
};
use rusqlite::{params, OptionalExtension, Row};

use super::{
    pages, storage, EvidenceLineageRepo, LineagePage, LineagePageRequest, LineageRepoError,
    LineageRepoResult, ProjectionClaim, ProjectionIntent, ProjectionProgress, ProjectionState,
    NATIVE_EXECUTION_PROJECTION,
};

const COLUMNS: &str =
    "SELECT case_id,intent_id,assertion_version_id,projection,manifest_sha256,ledger_sequence,
        state,owner_id,attempt_number,lease_until_ms,completed_items,cursor,failure_code
     FROM lineage_projection_intents";

impl<M: crate::CaseAccessMode> EvidenceLineageRepo<'_, M> {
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

    #[cfg(feature = "test-fixtures")]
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

    pub fn recoverable_projections_for_run(
        &self,
        key: &RunKey,
        projection: &str,
        now_ms: u64,
        snapshot: &LineageSnapshot,
        page: LineagePageRequest,
    ) -> LineageRepoResult<LineagePage<ProjectionIntent>> {
        storage::consistent_read(self.conn, || {
            key.validate()
                .map_err(|_| LineageRepoError::Invalid("projection run"))?;
            storage::text(projection)?;
            self.validate_snapshot(snapshot)?;
            if snapshot.case_id() != key.case_id {
                return Err(LineageRepoError::InvalidCursor);
            }
            storage::number(now_ms)?;
            let query = canonical_identity_digest(
                "native-lineage-run-recovery-v1",
                &(
                    key,
                    projection,
                    now_ms,
                    snapshot,
                    page.limit,
                    page.max_bytes,
                ),
            )?;
            page.validate(&query, snapshot.high_water())?;
            let (after, after_id) = page.after();
            pages::read(
                self.conn,
                RUN_RECOVERY,
                params![
                    key.case_id,
                    key.run_id,
                    projection,
                    now_ms,
                    snapshot.high_water(),
                    after,
                    after_id,
                    u32::from(page.limit) + 1,
                    NATIVE_EXECUTION_PROJECTION,
                ],
                &page,
                snapshot.high_water(),
                query,
                |row| parse(read_raw_at(row, 3)?),
            )
        })
    }
}

const RUN_RECOVERY: &str =
    "WITH eligible AS (
        SELECT * FROM lineage_projection_intents INDEXED BY idx_lineage_projection_recovery
        WHERE case_id=?1 AND projection=?3 AND state IN ('pending','failed')
        UNION ALL
        SELECT * FROM lineage_projection_intents INDEXED BY idx_lineage_projection_recovery
        WHERE case_id=?1 AND projection=?3 AND state='running' AND lease_until_ms<=?4
     )
     SELECT intent.ledger_sequence,intent.intent_id,
        length(CAST(intent.case_id||intent.intent_id||intent.assertion_version_id||
            intent.projection||intent.manifest_sha256||COALESCE(intent.owner_id,'')||
            COALESCE(intent.cursor,'')||COALESCE(intent.failure_code,'') AS BLOB))+256,
        intent.case_id,intent.intent_id,intent.assertion_version_id,intent.projection,
        intent.manifest_sha256,intent.ledger_sequence,intent.state,intent.owner_id,
        intent.attempt_number,intent.lease_until_ms,intent.completed_items,
        intent.cursor,intent.failure_code
     FROM eligible AS intent
     CROSS JOIN provenance_assertion_versions AS assertion
     CROSS JOIN structure_run_activity_checkpoints AS checkpoint
        INDEXED BY idx_structure_run_checkpoint_latest
     WHERE intent.case_id=?1
        AND assertion.case_id=intent.case_id AND assertion.version_id=intent.assertion_version_id
        AND checkpoint.case_id=?1 AND checkpoint.run_id=?2
        AND intent.case_id=checkpoint.case_id
        AND checkpoint.checkpoint_id='lineage:'||json_extract(checkpoint.checkpoint_json,'$.intentId')
        AND json_extract(checkpoint.checkpoint_json,'$.caseId')=checkpoint.case_id
        AND json_extract(checkpoint.checkpoint_json,'$.assertionVersionId')=intent.assertion_version_id
        AND json_extract(assertion.version_json,'$.definition.payload.manifest.binding.owner.key.caseId')=?1
        AND json_extract(assertion.version_json,'$.definition.payload.manifest.binding.owner.key.runId')=?2
        AND json_extract(assertion.version_json,'$.definition.payload.manifest.binding.owner.attemptId')=checkpoint.attempt_id
        AND json_extract(assertion.version_json,'$.definition.payload.manifest.binding.workKey')=checkpoint.work_key
        AND NOT EXISTS (
            SELECT 1 FROM structure_superseded_result_attempts AS superseded
            WHERE superseded.case_id=checkpoint.case_id AND superseded.run_id=checkpoint.run_id
                AND superseded.attempt_id=checkpoint.attempt_id
                AND superseded.owner_id=json_extract(assertion.version_json,'$.definition.payload.manifest.binding.owner.ownerId')
        )
        AND intent.ledger_sequence<=?5
        AND (?3=?9 OR EXISTS(SELECT 1 FROM lineage_projection_intents AS native
            WHERE native.case_id=intent.case_id AND native.assertion_version_id=intent.assertion_version_id
                AND native.projection=?9 AND native.state='completed'))
        AND (intent.ledger_sequence>?6 OR (intent.ledger_sequence=?6 AND intent.intent_id>?7))
     ORDER BY intent.ledger_sequence,intent.intent_id LIMIT ?8";

struct RawIntent {
    intent: ProjectionIntent,
    owner: Option<String>,
    attempt: u32,
    state: String,
}

fn read_raw(row: &Row<'_>) -> rusqlite::Result<RawIntent> {
    read_raw_at(row, 0)
}

fn read_raw_at(row: &Row<'_>, offset: usize) -> rusqlite::Result<RawIntent> {
    Ok(RawIntent {
        intent: ProjectionIntent {
            case_id: row.get(offset)?,
            intent_id: row.get(offset + 1)?,
            assertion_version_id: row.get(offset + 2)?,
            projection: row.get(offset + 3)?,
            manifest_sha256: row.get(offset + 4)?,
            ledger_sequence: row.get(offset + 5)?,
            state: ProjectionState::Pending,
            claim: None,
            lease_until_ms: row.get(offset + 9)?,
            progress: ProjectionProgress {
                completed_items: row.get(offset + 10)?,
                cursor: row.get(offset + 11)?,
            },
            failure_code: row.get(offset + 12)?,
        },
        state: row.get(offset + 6)?,
        owner: row.get(offset + 7)?,
        attempt: row.get(offset + 8)?,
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
