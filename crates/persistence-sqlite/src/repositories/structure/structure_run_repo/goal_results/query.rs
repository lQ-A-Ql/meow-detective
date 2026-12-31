use std::collections::{BTreeMap, BTreeSet};

use domain::structure::{
    RunKey, StructureGoal, StructureGoalReport, StructureGoalResult, StructureSubmission,
};
use rusqlite::params;

use super::super::{RunEvent, RunRepoError, RunRepoResult, StructureRunRepo};

pub(super) fn read<M: crate::CaseAccessMode>(
    repository: &StructureRunRepo<'_, M>,
    key: &RunKey,
    attempt_id: &str,
) -> RunRepoResult<Vec<StructureGoalResult>> {
    let run = repository.get(key)?.ok_or(RunRepoError::NotFound)?;
    repository
        .get_attempt(key, attempt_id)?
        .ok_or(RunRepoError::NotFound)?;
    let submission: StructureSubmission = serde_json::from_value(run.registration.request.payload)?;
    let mut results = BTreeMap::new();
    let mut after = 0u64;
    let mut bytes = 0u64;
    loop {
        let mut statement = repository.conn.prepare(
            "SELECT sequence,event_json FROM structure_run_events
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND sequence>?4 AND sequence<=?5
                AND json_extract(event_json,'$.kind') IN ('goal_result_recorded','goal_support_recorded')
             ORDER BY sequence LIMIT 128",
        )?;
        let mut rows = statement.query(params![
            key.case_id,
            key.run_id,
            attempt_id,
            after,
            run.event_sequence
        ])?;
        let mut count = 0usize;
        while let Some(row) = rows.next()? {
            after = row.get(0)?;
            let json: String = row.get(1)?;
            bytes = bytes
                .checked_add(json.len() as u64)
                .ok_or(RunRepoError::Limit("goal metadata bytes"))?;
            if bytes > submission.resource_policy.bytes {
                return Err(RunRepoError::Limit("goal metadata bytes"));
            }
            aggregate(&mut results, serde_json::from_str(&json)?)?;
            count += 1;
        }
        if count < 128 {
            let report = StructureGoalReport::new(results.into_values().collect())
                .map_err(|_| RunRepoError::Invalid("goal metadata"))?;
            return Ok(report.results);
        }
    }
}

type Identity = (String, StructureGoal, Option<String>);

fn aggregate(
    results: &mut BTreeMap<Identity, StructureGoalResult>,
    event: RunEvent,
) -> RunRepoResult<()> {
    match event {
        RunEvent::GoalResultRecorded {
            consumer_id,
            goal,
            profile_id,
            status,
            error,
        } => {
            let identity = (consumer_id.clone(), goal, profile_id.clone());
            let result = StructureGoalResult {
                consumer_id,
                goal,
                profile_id,
                status,
                error,
                work_keys: BTreeSet::new(),
                evidence_ids: BTreeSet::new(),
            };
            if results.insert(identity, result).is_some() {
                return Err(RunRepoError::Conflict("goal result identity"));
            }
        }
        RunEvent::GoalSupportRecorded {
            consumer_id,
            goal,
            profile_id,
            work_key,
            evidence_id,
        } => {
            let result = results
                .get_mut(&(consumer_id, goal, profile_id))
                .ok_or(RunRepoError::Invalid("goal support has no result"))?;
            if !result.work_keys.insert(work_key) {
                return Err(RunRepoError::Conflict("goal support identity"));
            }
            if let Some(evidence_id) = evidence_id {
                result.evidence_ids.insert(evidence_id);
            }
        }
        _ => return Err(RunRepoError::Invalid("goal event")),
    }
    Ok(())
}
