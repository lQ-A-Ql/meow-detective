use std::{collections::BTreeSet, fmt};

use serde::de::IgnoredAny;

use super::EvidenceLineageRelationDto;

pub const MAX_LINEAGE_JSON_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_LINEAGE_PAGE_BYTES: u32 = 4 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceLineageDtoError {
    Json,
    Decimal,
    Digest,
    Budget,
    Cursor,
    Relations,
}

impl fmt::Display for EvidenceLineageDtoError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Json => "lineage JSON must be a bounded nonempty object",
            Self::Decimal => "lineage integer must be canonical decimal u64 text",
            Self::Digest => "lineage digest must be lowercase SHA-256",
            Self::Budget => "lineage query or response exceeds its supported budget",
            Self::Cursor => "lineage cursor must be bounded opaque ASCII text",
            Self::Relations => "lineage relation filters must be unique",
        })
    }
}

impl std::error::Error for EvidenceLineageDtoError {}
type Result<T = ()> = std::result::Result<T, EvidenceLineageDtoError>;

pub(super) fn object(value: &str) -> Result {
    if value.len() > MAX_LINEAGE_JSON_BYTES {
        return Err(EvidenceLineageDtoError::Json);
    }
    let object: std::collections::BTreeMap<String, IgnoredAny> =
        serde_json::from_str(value).map_err(|_| EvidenceLineageDtoError::Json)?;
    if object.is_empty() {
        return Err(EvidenceLineageDtoError::Json);
    }
    Ok(())
}

pub(super) fn decimal(value: &str) -> Result<u64> {
    if value.is_empty()
        || value.len() > 20
        || value.len() > 1 && value.starts_with('0')
        || !value.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(EvidenceLineageDtoError::Decimal);
    }
    value.parse().map_err(|_| EvidenceLineageDtoError::Decimal)
}

pub(super) fn digest(value: &str) -> Result {
    if value.len() != 64
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(EvidenceLineageDtoError::Digest);
    }
    Ok(())
}

pub(super) fn cursor(value: Option<&str>) -> Result {
    if value.is_some_and(|value| {
        value.is_empty() || value.len() > 1024 || !value.bytes().all(|byte| byte.is_ascii_graphic())
    }) {
        return Err(EvidenceLineageDtoError::Cursor);
    }
    Ok(())
}

pub(super) fn relations(values: &[EvidenceLineageRelationDto]) -> Result {
    if values.len() > 8 || values.iter().collect::<BTreeSet<_>>().len() != values.len() {
        return Err(EvidenceLineageDtoError::Relations);
    }
    Ok(())
}
