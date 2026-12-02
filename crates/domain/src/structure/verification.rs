use serde::{Deserialize, Deserializer, Serialize};

use super::{
    canonical_identity_digest, ByteRangeSet, CanonicalIdentityError, NativeReadTraceRef,
    ReadVerification, SourceRevisionRef, StructureAttemptRef,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VerificationReceipt {
    pub id: String,
    pub source_revision: SourceRevisionRef,
    pub dependency_revisions: Vec<SourceRevisionRef>,
    pub scope_fingerprint: String,
    pub generation_identity: String,
    pub target_fingerprint: String,
    pub adapter_version: String,
    pub policy_version: String,
    pub ranges: ByteRangeSet,
    pub bytes_verified: u64,
    pub output_sha256: String,
    pub expected_sha256: Option<String>,
    pub verification: ReadVerification,
    pub attempt: StructureAttemptRef,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native_trace: Option<NativeReadTraceRef>,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct VerificationReceiptIdentity<'a> {
    pub scope: &'a str,
    pub generation: &'a str,
    pub target: &'a str,
    pub ranges: &'a ByteRangeSet,
    pub adapter: &'a str,
    pub policy: &'a str,
    pub verification: ReadVerification,
    pub expected: Option<&'a str>,
    pub attempt: &'a StructureAttemptRef,
}

impl VerificationReceiptIdentity<'_> {
    pub fn id(&self) -> Result<String, CanonicalIdentityError> {
        canonical_identity_digest("registered-verification-receipt-v1", self)
    }
}

impl VerificationReceipt {
    /// Checks persisted structure and identity; live read validity belongs to the verified proof.
    pub fn validate(&self) -> Result<(), VerificationReceiptError> {
        revision(&self.source_revision)?;
        for (value, field) in [
            (self.generation_identity.as_str(), "generation_identity"),
            (self.target_fingerprint.as_str(), "target_fingerprint"),
            (self.adapter_version.as_str(), "adapter_version"),
            (self.policy_version.as_str(), "policy_version"),
            (self.attempt.attempt_id.as_str(), "attempt_id"),
            (self.attempt.owner.as_str(), "owner"),
        ] {
            text(value, field)?;
        }
        digest(&self.scope_fingerprint, "scope_fingerprint")?;
        digest(&self.output_sha256, "output_sha256")?;
        if let Some(expected) = &self.expected_sha256 {
            digest(expected, "expected_sha256")?;
            if expected != &self.output_sha256 {
                return Err(VerificationReceiptError::DigestMismatch);
            }
        }
        self.ranges
            .validate()
            .map_err(|_| VerificationReceiptError::Ranges)?;
        if self.bytes_verified != self.ranges.covered_bytes() {
            return Err(VerificationReceiptError::IncompleteCoverage);
        }
        for dependency in &self.dependency_revisions {
            revision(dependency)?;
            if dependency.case_id != self.source_revision.case_id {
                return Err(VerificationReceiptError::Dependencies);
            }
        }
        if self
            .dependency_revisions
            .windows(2)
            .any(|pair| pair[0].source_id >= pair[1].source_id)
            || !self.dependency_revisions.contains(&self.source_revision)
        {
            return Err(VerificationReceiptError::Dependencies);
        }
        if self.id != self.canonical_id()? {
            return Err(VerificationReceiptError::IdentityMismatch);
        }
        if let Some(trace) = &self.native_trace {
            trace
                .validate()
                .map_err(|_| VerificationReceiptError::Field("native_trace"))?;
        }
        Ok(())
    }

    /// Historical receipts retain their original identity; traced receipts bind their sealed output.
    pub fn canonical_id(&self) -> Result<String, CanonicalIdentityError> {
        let identity = VerificationReceiptIdentity {
            scope: &self.scope_fingerprint,
            generation: &self.generation_identity,
            target: &self.target_fingerprint,
            ranges: &self.ranges,
            adapter: &self.adapter_version,
            policy: &self.policy_version,
            verification: self.verification,
            expected: self.expected_sha256.as_deref(),
            attempt: &self.attempt,
        };
        match &self.native_trace {
            Some(trace) => canonical_identity_digest(
                "registered-verification-receipt-v2",
                &(identity, &self.output_sha256, trace),
            ),
            None => identity.id(),
        }
    }
}

impl<'de> Deserialize<'de> for VerificationReceipt {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(
            remote = "VerificationReceipt",
            rename_all = "camelCase",
            deny_unknown_fields
        )]
        struct Record {
            id: String,
            source_revision: SourceRevisionRef,
            dependency_revisions: Vec<SourceRevisionRef>,
            scope_fingerprint: String,
            generation_identity: String,
            target_fingerprint: String,
            adapter_version: String,
            policy_version: String,
            ranges: ByteRangeSet,
            bytes_verified: u64,
            output_sha256: String,
            expected_sha256: Option<String>,
            verification: ReadVerification,
            #[serde(deserialize_with = "deserialize_attempt")]
            attempt: StructureAttemptRef,
            native_trace: Option<NativeReadTraceRef>,
        }
        let receipt = Record::deserialize(deserializer)?;
        receipt.validate().map_err(serde::de::Error::custom)?;
        Ok(receipt)
    }
}

fn deserialize_attempt<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<StructureAttemptRef, D::Error> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Record {
        attempt_id: String,
        owner: String,
    }
    let record = Record::deserialize(deserializer)?;
    Ok(StructureAttemptRef {
        attempt_id: record.attempt_id,
        owner: record.owner,
    })
}

#[derive(Debug, thiserror::Error)]
pub enum VerificationReceiptError {
    #[error("verification receipt field '{0}' is invalid")]
    Field(&'static str),
    #[error("verification receipt digest '{0}' is invalid")]
    Digest(&'static str),
    #[error("verification receipt expected digest does not match its output")]
    DigestMismatch,
    #[error("verification receipt ranges are invalid")]
    Ranges,
    #[error("verification receipt does not cover all declared bytes")]
    IncompleteCoverage,
    #[error("verification receipt dependencies must be distinct ordered sources in the same case")]
    Dependencies,
    #[error("verification receipt does not match its native identity")]
    IdentityMismatch,
    #[error(transparent)]
    Identity(#[from] CanonicalIdentityError),
}

fn text(value: &str, field: &'static str) -> Result<(), VerificationReceiptError> {
    if value.trim().is_empty() || value.chars().any(char::is_control) {
        return Err(VerificationReceiptError::Field(field));
    }
    Ok(())
}

fn revision(value: &SourceRevisionRef) -> Result<(), VerificationReceiptError> {
    text(&value.case_id, "case_id")?;
    text(&value.source_id, "source_id")?;
    if value.revision == 0 {
        return Err(VerificationReceiptError::Field("source_revision"));
    }
    Ok(())
}

fn digest(value: &str, field: &'static str) -> Result<(), VerificationReceiptError> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(VerificationReceiptError::Digest(field));
    }
    Ok(())
}
