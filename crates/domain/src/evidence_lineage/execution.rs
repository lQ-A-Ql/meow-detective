use serde::{Deserialize, Serialize};

use crate::structure::{canonical_identity, StructureAttemptRef};

use super::{validation, EvidenceKind, EvidenceLineageError, EvidenceRef, VerificationClaim};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "ExecutionRecord")]
pub struct ExecutionEvidenceLink {
    id: String,
    subject: EvidenceRef,
    run_id: String,
    work_key: String,
    attempt: StructureAttemptRef,
    verification: VerificationClaim,
}

impl ExecutionEvidenceLink {
    pub fn new(
        subject: EvidenceRef,
        run_id: impl Into<String>,
        work_key: impl Into<String>,
        attempt: StructureAttemptRef,
        verification: VerificationClaim,
    ) -> Result<Self, EvidenceLineageError> {
        let mut value = Self {
            id: String::new(),
            subject,
            run_id: run_id.into(),
            work_key: work_key.into(),
            attempt,
            verification,
        };
        value.validate_fields()?;
        value.id = value.canonical_id()?;
        Ok(value)
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn subject(&self) -> &EvidenceRef {
        &self.subject
    }

    pub fn run_id(&self) -> &str {
        &self.run_id
    }

    pub fn work_key(&self) -> &str {
        &self.work_key
    }

    pub fn attempt(&self) -> &StructureAttemptRef {
        &self.attempt
    }

    pub fn verification(&self) -> &VerificationClaim {
        &self.verification
    }

    pub fn validate(&self) -> Result<(), EvidenceLineageError> {
        self.validate_fields()?;
        if self.id != self.canonical_id()? {
            return Err(EvidenceLineageError::IdentityMismatch);
        }
        Ok(())
    }

    fn validate_fields(&self) -> Result<(), EvidenceLineageError> {
        self.subject.validate()?;
        if !matches!(
            self.subject.kind(),
            EvidenceKind::Assertion | EvidenceKind::Target
        ) {
            return Err(EvidenceLineageError::InvalidExecutionSubject);
        }
        validation::text(&self.run_id, "run_id")?;
        validation::text(&self.work_key, "work_key")?;
        validation::text(&self.attempt.attempt_id, "attempt_id")?;
        validation::text(&self.attempt.owner, "owner")?;
        self.verification.validate()?;
        let generation = self.verification.receipt().generation();
        validation::same_case(self.subject.case_id(), generation.case_id())?;
        if self
            .subject
            .generation()
            .is_some_and(|subject| subject != generation)
        {
            return Err(EvidenceLineageError::ReceiptGenerationMismatch);
        }
        Ok(())
    }

    fn canonical_id(&self) -> Result<String, EvidenceLineageError> {
        Ok(canonical_identity(
            "execution-evidence-link-v1",
            &(
                &self.subject,
                &self.run_id,
                &self.work_key,
                &self.attempt,
                &self.verification,
            ),
        )?)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ExecutionRecord {
    id: String,
    subject: EvidenceRef,
    run_id: String,
    work_key: String,
    #[serde(deserialize_with = "validation::deserialize_attempt")]
    attempt: StructureAttemptRef,
    verification: VerificationClaim,
}

impl TryFrom<ExecutionRecord> for ExecutionEvidenceLink {
    type Error = EvidenceLineageError;

    fn try_from(record: ExecutionRecord) -> Result<Self, Self::Error> {
        let value = Self {
            id: record.id,
            subject: record.subject,
            run_id: record.run_id,
            work_key: record.work_key,
            attempt: record.attempt,
            verification: record.verification,
        };
        value.validate()?;
        Ok(value)
    }
}
