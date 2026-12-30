use std::collections::BTreeMap;

use domain::{
    evidence_lineage::{EvidenceRef, GenerationRef},
    structure::{ActivitySubject, RunOwner, TargetResult},
};
use persistence_sqlite::repositories::StoredStructureReceipt;
use persistence_sqlite::repositories::StructureReceiptRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use persistence_sqlite::CaseReadAccess;

use crate::structure_runtime::ActivityDefinition;

use super::{Result, StructureRunQueryError as Error};

pub(super) struct LineageSubjects {
    pub targets: Vec<EvidenceRef>,
    pub sources: Vec<EvidenceRef>,
}

pub(super) fn subjects(
    connection: &(impl CaseReadAccess + ?Sized),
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
            ActivitySubject::InputSet { revision } => {
                for member in revision.members() {
                    if member.capture.source.case_id != owner.key.case_id {
                        return Err(Error::InvalidStoredRecord);
                    }
                    let reference = EvidenceRef::source_revision(member.capture.source.clone())
                        .map_err(|_| Error::InvalidStoredRecord)?;
                    sources.insert(
                        reference
                            .canonical_id()
                            .map_err(|_| Error::InvalidStoredRecord)?,
                        reference,
                    );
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
    connection: &(impl CaseReadAccess + ?Sized),
    owner: &RunOwner,
    high_water: u64,
    target: &str,
    receipt: &str,
) -> Result<Option<ActivitySubject>> {
    let row = StructureRunRepo::new(connection)
        .activity_receipt_definition(owner, high_water, target, receipt)?;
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
