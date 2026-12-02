use serde::{de::DeserializeOwned, Deserializer};

use super::validation::{self, DtoResult, MAX_STRUCTURE_RUN_SUBMISSION_BYTES};

fn checked<'de, D, T>(
    deserializer: D,
    validate: impl FnOnce(&T) -> DtoResult,
) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let value = T::deserialize(deserializer)?;
    validate(&value).map_err(serde::de::Error::custom)?;
    Ok(value)
}

pub(super) fn text<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    checked(deserializer, |value: &String| {
        validation::text(value, "identifier")
    })
}

pub(super) fn decimal<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    checked(deserializer, |value: &String| {
        validation::decimal(value, "integer").map(|_| ())
    })
}

pub(super) fn positive_sequence<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<String, D::Error> {
    checked(deserializer, |value: &String| {
        if validation::decimal(value, "sequence")? == 0 {
            return Err(super::StructureRunDtoError::InvalidEventOrder);
        }
        Ok(())
    })
}

pub(super) fn submission_json<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<String, D::Error> {
    checked(deserializer, |value: &String| {
        validation::json_object(value, "submissionJson", MAX_STRUCTURE_RUN_SUBMISSION_BYTES)
    })
}

pub(super) fn optional_json<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    checked(deserializer, |value: &Option<String>| {
        validation::optional_json(value.as_deref(), "JSON text")
    })
}

pub(super) fn cursor<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    checked(deserializer, |value: &Option<String>| {
        validation::cursor(value.as_deref())
    })
}

pub(super) fn limit<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u16, D::Error> {
    checked(deserializer, |value| validation::limit(*value))
}

pub(super) fn page_bytes<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    checked(deserializer, |value| validation::page_bytes(*value))
}

pub(super) fn target_ids<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<String>, D::Error> {
    checked(deserializer, |value: &Vec<String>| {
        validation::target_ids(value)
    })
}

pub(super) fn entries<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    checked(deserializer, |value: &Vec<T>| {
        validation::page_len(value.len())
    })
}

pub(super) fn attempt_number<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    checked(deserializer, |value| validation::attempt_number(*value))
}
