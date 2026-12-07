use std::collections::BTreeMap;

use domain::{
    evidence_lineage::{EvidenceRef, GenerationRef},
    structure::{ActivitySubject, RunOwner, TargetResult},
};
use persistence_sqlite::repositories::structure_receipt_repo::{
    StoredStructureReceipt, StructureReceiptRepo,
};
use rusqlite::{params, Connection, OptionalExtension};

use crate::structure_runtime::ActivityDefinition;

use super::{Result, StructureRunQueryError as Error};

pub(super) struct LineageSubjects {
    pub targets: Vec<EvidenceRef>,
    pub sources: Vec<EvidenceRef>,
}

pub(super) fn subjects(
    connection: &Connection,
    owner: &RunOwner,
    high_water: u64,
    result: &TargetResult,
) -> Result<LineageSubjects> {
    let receipts = StructureReceiptRepo::new(connection);
    let mut targets = BTreeMap::new();
    let mut sources = BTreeMap::new();
    for id in &result.evidence_ids {
        let Some(receipt) = receipts.get_for_run(owner, id)? else {
            continue;
        };
        let Some(subject) = activity_subject(connection, owner, high_water, &result.target_id, id)?
        else {
            continue;
        };
        let (source, generation) = match receipt {
            StoredStructureReceipt::Range(receipt) => {
                (receipt.source_revision, receipt.generation_identity)
            }
            StoredStructureReceipt::Snapshot(receipt) => {
                if receipt.target_id != result.target_id {
                    return Err(Error::InvalidStoredRecord);
                }
                (receipt.source_revision, receipt.generation_identity)
            }
        };
        let source_reference =
            EvidenceRef::source_revision(source.clone()).map_err(|_| Error::InvalidStoredRecord)?;
        sources.insert(
            source_reference
                .canonical_id()
                .map_err(|_| Error::InvalidStoredRecord)?,
            source_reference,
        );
        match subject {
            ActivitySubject::Target { .. } => {
                let generation = GenerationRef::new(source, generation)
                    .map_err(|_| Error::InvalidStoredRecord)?;
                let reference = EvidenceRef::target(generation, &result.target_id)
                    .map_err(|_| Error::InvalidStoredRecord)?;
                targets.insert(
                    reference
                        .canonical_id()
                        .map_err(|_| Error::InvalidStoredRecord)?,
                    reference,
                );
            }
            ActivitySubject::Source { capture } => {
                if capture.source != source {
                    return Err(Error::InvalidStoredRecord);
                }
            }
        }
    }
    Ok(LineageSubjects {
        targets: targets.into_values().collect(),
        sources: sources.into_values().collect(),
    })
}

fn activity_subject(
    connection: &Connection,
    owner: &RunOwner,
    high_water: u64,
    target: &str,
    receipt: &str,
) -> Result<Option<ActivitySubject>> {
    let row: Option<(String, String, String)> = connection
        .query_row(
            "SELECT activity.work_key,activity.definition_sha256,definition.definition_json
             FROM structure_run_activity_links AS link
             JOIN structure_activities AS activity ON activity.case_id=link.case_id
                AND activity.run_id=link.activity_run_id AND activity.work_key=link.work_key
             JOIN structure_run_activity_definitions AS definition ON definition.case_id=link.case_id
                AND definition.run_id=link.run_id AND definition.work_key=link.work_key
             WHERE link.case_id=?1 AND link.run_id=?2 AND link.attempt_id=?3
                AND activity.attempt_id=?3 AND activity.owner_id=?4
                AND activity.target_id=?5 AND activity.output_receipt=?6
                AND activity.state='succeeded' AND link.event_sequence<=?7
             ORDER BY link.event_sequence LIMIT 1",
            params![
                owner.key.case_id, owner.key.run_id, owner.attempt_id, owner.owner_id,
                target, receipt, high_water,
            ],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let Some((key, digest, json)) = row else {
        return Ok(None);
    };
    let definition: ActivityDefinition =
        serde_json::from_str(&json).map_err(|_| Error::InvalidStoredRecord)?;
    definition
        .validate()
        .map_err(|_| Error::InvalidStoredRecord)?;
    if definition.key().map_err(|_| Error::InvalidStoredRecord)? != key
        || definition
            .definition_digest()
            .map_err(|_| Error::InvalidStoredRecord)?
            != digest
    {
        return Err(Error::InvalidStoredRecord);
    }
    if definition
        .subject
        .identity()
        .map_err(|_| Error::InvalidStoredRecord)?
        != target
    {
        return Err(Error::InvalidStoredRecord);
    }
    Ok(Some(definition.subject))
}
