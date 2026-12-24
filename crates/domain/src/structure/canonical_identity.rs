use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

const MAX_IDENTITY_DEPTH: usize = 64;
const MAX_IDENTITY_VALUES: usize = 65_536;

#[derive(Debug, thiserror::Error)]
pub enum CanonicalIdentityError {
    #[error("identity domain is empty")]
    EmptyDomain,
    #[error("identity contains a floating-point number")]
    FloatingPoint,
    #[error("identity exceeds its structural limit")]
    StructuralLimit,
    #[error("identity serialization rejected a value: {0}")]
    InvalidValue(String),
    #[error("identity serialization failed: {0}")]
    Serialization(#[from] serde_json::Error),
}

impl serde::ser::Error for CanonicalIdentityError {
    fn custom<T: std::fmt::Display>(message: T) -> Self {
        Self::InvalidValue(message.to_string())
    }
}

#[derive(Serialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
enum CanonicalValue {
    Null,
    Bool(bool),
    Integer(String),
    String(String),
    Sequence(Vec<CanonicalValue>),
    Object(BTreeMap<String, CanonicalValue>),
}

pub fn canonical_identity<T: Serialize + ?Sized>(
    domain: &str,
    value: &T,
) -> Result<String, CanonicalIdentityError> {
    if domain.is_empty() {
        return Err(CanonicalIdentityError::EmptyDomain);
    }
    let payload = canonical_bytes(value)?;
    Ok(format!(
        "{domain}-{}",
        internal_identity_digest(domain, &payload)
    ))
}

/// An unprefixed BLAKE3-256 fingerprint for internal keys and cache identity.
pub fn canonical_blake3<T: Serialize + ?Sized>(
    domain: &str,
    value: &T,
) -> Result<String, CanonicalIdentityError> {
    if domain.is_empty() {
        return Err(CanonicalIdentityError::EmptyDomain);
    }
    Ok(internal_identity_digest(domain, &canonical_bytes(value)?)
        .to_hex()
        .to_string())
}

pub fn canonical_identity_pair<T: Serialize + ?Sized>(
    identity_domain: &str,
    digest_domain: &str,
    value: &T,
) -> Result<(String, String), CanonicalIdentityError> {
    if identity_domain.is_empty() || digest_domain.is_empty() {
        return Err(CanonicalIdentityError::EmptyDomain);
    }
    let payload = canonical_bytes(value)?;
    Ok((
        format!(
            "{identity_domain}-{}",
            internal_identity_digest(identity_domain, &payload)
        ),
        sha256_digest_bytes(digest_domain, &payload),
    ))
}

fn canonical_bytes<T: Serialize + ?Sized>(value: &T) -> Result<Vec<u8>, CanonicalIdentityError> {
    Ok(serde_json::to_vec(&validated_value(value)?)?)
}

fn validated_value<T: Serialize + ?Sized>(
    value: &T,
) -> Result<CanonicalValue, CanonicalIdentityError> {
    value.serialize(&mut super::identity_validation::IdentityValidation::default())?;
    let mut remaining = MAX_IDENTITY_VALUES;
    canonical_value(serde_json::to_value(value)?, 0, &mut remaining)
}

/// Apply the same canonical validation without building the final bytes or hashing them.
pub(crate) fn validate_canonical_value<T: Serialize + ?Sized>(
    value: &T,
) -> Result<(), CanonicalIdentityError> {
    validated_value(value).map(|_| ())
}

/// Legacy SHA-256 digest for fields explicitly declared as SHA-256.
pub(super) fn canonical_sha256<T: Serialize + ?Sized>(
    domain: &str,
    value: &T,
) -> Result<String, CanonicalIdentityError> {
    if domain.is_empty() {
        return Err(CanonicalIdentityError::EmptyDomain);
    }
    Ok(sha256_digest_bytes(domain, &canonical_bytes(value)?))
}

fn internal_identity_digest(domain: &str, payload: &[u8]) -> blake3::Hash {
    let mut digest = blake3::Hasher::new();
    digest.update(&(domain.len() as u64).to_le_bytes());
    digest.update(domain.as_bytes());
    digest.update(&(payload.len() as u64).to_le_bytes());
    digest.update(payload);
    digest.finalize()
}

fn sha256_digest_bytes(domain: &str, payload: &[u8]) -> String {
    let mut digest = Sha256::new();
    digest.update((domain.len() as u64).to_le_bytes());
    digest.update(domain.as_bytes());
    digest.update((payload.len() as u64).to_le_bytes());
    digest.update(payload);
    hex::encode(digest.finalize())
}

fn canonical_value(
    value: Value,
    depth: usize,
    remaining: &mut usize,
) -> Result<CanonicalValue, CanonicalIdentityError> {
    if depth > MAX_IDENTITY_DEPTH || *remaining == 0 {
        return Err(CanonicalIdentityError::StructuralLimit);
    }
    *remaining -= 1;
    Ok(match value {
        Value::Null => CanonicalValue::Null,
        Value::Bool(value) => CanonicalValue::Bool(value),
        Value::String(value) => CanonicalValue::String(value),
        Value::Number(value) => CanonicalValue::Integer(
            value
                .as_i64()
                .map(|value| value.to_string())
                .or_else(|| value.as_u64().map(|value| value.to_string()))
                .ok_or(CanonicalIdentityError::FloatingPoint)?,
        ),
        Value::Array(values) => CanonicalValue::Sequence(
            values
                .into_iter()
                .map(|value| canonical_value(value, depth + 1, remaining))
                .collect::<Result<_, _>>()?,
        ),
        Value::Object(values) => CanonicalValue::Object(
            values
                .into_iter()
                .map(|(key, value)| {
                    canonical_value(value, depth + 1, remaining).map(|value| (key, value))
                })
                .collect::<Result<_, _>>()?,
        ),
    })
}
