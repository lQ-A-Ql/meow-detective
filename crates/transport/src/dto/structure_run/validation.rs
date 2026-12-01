use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::de::IgnoredAny;

pub const MAX_STRUCTURE_RUN_SUBMISSION_BYTES: usize = 256 * 1024;
pub const MAX_STRUCTURE_RUN_PAGE_BYTES: u32 = 4 * 1024 * 1024;
pub const MAX_STRUCTURE_RUN_PAGE_LIMIT: u16 = 512;
pub const MAX_STRUCTURE_RUN_CURSOR_BYTES: usize = 16 * 1024;
pub const MAX_STRUCTURE_RUN_TARGETS: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StructureRunDtoError {
    InvalidText(&'static str),
    InvalidDecimal(&'static str),
    InvalidJson(&'static str),
    InvalidCursor,
    InvalidLimit,
    InvalidPageBytes,
    InvalidTargetScope,
    InvalidAttemptNumber,
    InvalidList(&'static str),
    InvalidEventOrder,
    InvalidActivityOutcome,
    TargetResultMismatch(&'static str),
}

impl fmt::Display for StructureRunDtoError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidText(field) => write!(formatter, "{field} must be nonempty bounded text"),
            Self::InvalidDecimal(field) => {
                write!(formatter, "{field} must be canonical decimal u64 text")
            }
            Self::InvalidJson(field) => {
                write!(
                    formatter,
                    "{field} must contain a nonempty bounded JSON object"
                )
            }
            Self::InvalidCursor => formatter.write_str("cursor must be bounded opaque ASCII text"),
            Self::InvalidLimit => formatter.write_str("limit must be within 1..=512"),
            Self::InvalidPageBytes => formatter.write_str("pageBytes must be within 1..=4194304"),
            Self::InvalidTargetScope => {
                formatter.write_str("targets scope requires 1..=4096 unique target identifiers")
            }
            Self::InvalidAttemptNumber => formatter.write_str("attemptNumber must be positive"),
            Self::InvalidList(field) => {
                write!(formatter, "{field} contains too many or duplicate items")
            }
            Self::InvalidEventOrder => {
                formatter.write_str("event sequence must increase within the same run")
            }
            Self::InvalidActivityOutcome => {
                formatter.write_str("activity state disagrees with its receipt or error")
            }
            Self::TargetResultMismatch(field) => {
                write!(formatter, "target result does not match {field}")
            }
        }
    }
}

impl std::error::Error for StructureRunDtoError {}

pub type DtoResult<T = ()> = Result<T, StructureRunDtoError>;

pub(super) fn text(value: &str, field: &'static str) -> DtoResult {
    if value.trim().is_empty() || value.len() > 512 || value.chars().any(char::is_control) {
        return Err(StructureRunDtoError::InvalidText(field));
    }
    Ok(())
}

pub(super) fn decimal(value: &str, field: &'static str) -> DtoResult<u64> {
    if value.is_empty()
        || value.len() > 20
        || (value.len() > 1 && value.starts_with('0'))
        || !value.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(StructureRunDtoError::InvalidDecimal(field));
    }
    value
        .parse()
        .map_err(|_| StructureRunDtoError::InvalidDecimal(field))
}

pub(super) fn json_object(value: &str, field: &'static str, max_bytes: usize) -> DtoResult {
    if value.len() > max_bytes {
        return Err(StructureRunDtoError::InvalidJson(field));
    }
    // Only syntax is checked here. Services must deserialize the owning domain schema.
    let object: BTreeMap<String, IgnoredAny> =
        serde_json::from_str(value).map_err(|_| StructureRunDtoError::InvalidJson(field))?;
    if object.is_empty() {
        return Err(StructureRunDtoError::InvalidJson(field));
    }
    Ok(())
}

pub(super) fn result_json(value: &str, field: &'static str) -> DtoResult {
    json_object(value, field, MAX_STRUCTURE_RUN_PAGE_BYTES as usize)
}

pub(super) fn optional_json(value: Option<&str>, field: &'static str) -> DtoResult {
    if let Some(value) = value {
        result_json(value, field)?;
    }
    Ok(())
}

pub(super) fn optional_text(value: Option<&str>, field: &'static str) -> DtoResult {
    if let Some(value) = value {
        text(value, field)?;
    }
    Ok(())
}

pub(super) fn cursor(value: Option<&str>) -> DtoResult {
    if value.is_some_and(|value| {
        value.is_empty()
            || value.len() > MAX_STRUCTURE_RUN_CURSOR_BYTES
            || !value.bytes().all(|byte| byte.is_ascii_graphic())
    }) {
        return Err(StructureRunDtoError::InvalidCursor);
    }
    Ok(())
}

pub(super) fn limit(value: u16) -> DtoResult {
    if !(1..=MAX_STRUCTURE_RUN_PAGE_LIMIT).contains(&value) {
        return Err(StructureRunDtoError::InvalidLimit);
    }
    Ok(())
}

pub(super) fn page_bytes(value: u32) -> DtoResult {
    if !(1..=MAX_STRUCTURE_RUN_PAGE_BYTES).contains(&value) {
        return Err(StructureRunDtoError::InvalidPageBytes);
    }
    Ok(())
}

pub(super) fn identifiers(values: &[String], field: &'static str) -> DtoResult {
    if values.len() > MAX_STRUCTURE_RUN_TARGETS {
        return Err(StructureRunDtoError::InvalidList(field));
    }
    let mut seen = BTreeSet::new();
    for value in values {
        text(value, field)?;
        if !seen.insert(value) {
            return Err(StructureRunDtoError::InvalidList(field));
        }
    }
    Ok(())
}

pub(super) fn target_ids(values: &[String]) -> DtoResult {
    if values.is_empty() {
        return Err(StructureRunDtoError::InvalidTargetScope);
    }
    identifiers(values, "targetIds").map_err(|_| StructureRunDtoError::InvalidTargetScope)
}

pub(super) fn page_len(length: usize) -> DtoResult {
    if length > usize::from(MAX_STRUCTURE_RUN_PAGE_LIMIT) {
        return Err(StructureRunDtoError::InvalidList("entries"));
    }
    Ok(())
}

pub(super) fn attempt_number(value: u32) -> DtoResult {
    if value == 0 {
        return Err(StructureRunDtoError::InvalidAttemptNumber);
    }
    Ok(())
}
