use serde::{Deserialize, Deserializer, Serialize};

use crate::structure::{canonical_identity, SourceRevisionRef, StructureAttemptRef};

use super::EvidenceLineageError;

pub(super) const MAX_REFERENCE_TEXT: usize = 4096;
pub(super) const MAX_FACT_INPUTS: usize = 1024;
pub(super) const MAX_SUPPORT_GROUPS: usize = 256;

pub(super) fn text(value: &str, field: &'static str) -> Result<(), EvidenceLineageError> {
    if value.is_empty()
        || value.len() > MAX_REFERENCE_TEXT
        || value.trim() != value
        || value.chars().any(char::is_control)
    {
        return Err(EvidenceLineageError::InvalidText { field });
    }
    Ok(())
}

pub(super) fn digest(value: &str, field: &'static str) -> Result<(), EvidenceLineageError> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(EvidenceLineageError::InvalidDigest { field });
    }
    Ok(())
}

pub(super) fn revision(value: &SourceRevisionRef) -> Result<(), EvidenceLineageError> {
    text(&value.case_id, "case_id")?;
    text(&value.source_id, "source_id")?;
    if value.revision == 0 {
        return Err(EvidenceLineageError::UnregisteredRevision);
    }
    Ok(())
}

pub(super) fn same_case(expected: &str, actual: &str) -> Result<(), EvidenceLineageError> {
    if expected != actual {
        return Err(EvidenceLineageError::CrossCaseReference);
    }
    Ok(())
}

pub(super) fn bounded(
    length: usize,
    maximum: usize,
    field: &'static str,
) -> Result<(), EvidenceLineageError> {
    if length == 0 || length > maximum {
        return Err(EvidenceLineageError::CollectionBound { field });
    }
    Ok(())
}

pub(super) fn canonical_set<T: Serialize>(
    values: Vec<T>,
    maximum: usize,
    field: &'static str,
) -> Result<Vec<T>, EvidenceLineageError> {
    if values.len() > maximum {
        return Err(EvidenceLineageError::CollectionBound { field });
    }
    let mut keyed = values
        .into_iter()
        .map(|value| canonical_identity("lineage-set-member-v1", &value).map(|key| (key, value)))
        .collect::<Result<Vec<_>, _>>()?;
    keyed.sort_by(|left, right| left.0.cmp(&right.0));
    if keyed.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return Err(EvidenceLineageError::Duplicate { field });
    }
    Ok(keyed.into_iter().map(|(_, value)| value).collect())
}

pub(super) fn deserialize_revision<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<SourceRevisionRef, D::Error> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Record {
        case_id: String,
        source_id: String,
        revision: u64,
    }
    let record = Record::deserialize(deserializer)?;
    let value = SourceRevisionRef {
        case_id: record.case_id,
        source_id: record.source_id,
        revision: record.revision,
    };
    revision(&value).map_err(serde::de::Error::custom)?;
    Ok(value)
}

pub(super) fn deserialize_attempt<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<StructureAttemptRef, D::Error> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Record {
        attempt_id: String,
        owner: String,
    }
    let record = Record::deserialize(deserializer)?;
    text(&record.attempt_id, "attempt_id").map_err(serde::de::Error::custom)?;
    text(&record.owner, "owner").map_err(serde::de::Error::custom)?;
    Ok(StructureAttemptRef {
        attempt_id: record.attempt_id,
        owner: record.owner,
    })
}
