use serde::{Deserialize, Deserializer, Serialize};

use super::{
    validation::{self, DtoResult},
    wire, StructureRunDtoError,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureReceiptRequestDto {
    #[serde(deserialize_with = "wire::text")]
    pub run_id: String,
    #[serde(deserialize_with = "wire::text")]
    pub attempt_id: String,
    #[serde(deserialize_with = "wire::text")]
    pub receipt_id: String,
}

impl StructureReceiptRequestDto {
    pub fn validate(&self) -> DtoResult {
        validation::text(&self.run_id, "runId")?;
        validation::text(&self.attempt_id, "attemptId")?;
        validation::text(&self.receipt_id, "receiptId")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureReceiptDto {
    pub run_id: String,
    pub attempt_id: String,
    pub receipt_id: String,
    pub receipt_json: String,
}

impl StructureReceiptDto {
    pub fn validate(&self) -> DtoResult {
        StructureReceiptRequestDto {
            run_id: self.run_id.clone(),
            attempt_id: self.attempt_id.clone(),
            receipt_id: self.receipt_id.clone(),
        }
        .validate()?;
        validation::result_json(&self.receipt_json, "receiptJson")?;
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Envelope {
            kind: ReceiptKind,
            receipt: Body,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "snake_case")]
        enum ReceiptKind {
            Range,
            Snapshot,
        }
        #[derive(Deserialize)]
        struct Body {
            id: String,
            attempt: Attempt,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        struct Attempt {
            attempt_id: String,
            owner: String,
        }
        let envelope: Envelope = serde_json::from_str(&self.receipt_json)
            .map_err(|_| StructureRunDtoError::InvalidJson("receiptJson"))?;
        match envelope.kind {
            ReceiptKind::Range | ReceiptKind::Snapshot => {}
        }
        validation::text(&envelope.receipt.attempt.owner, "owner")?;
        if envelope.receipt.id != self.receipt_id
            || envelope.receipt.attempt.attempt_id != self.attempt_id
        {
            return Err(StructureRunDtoError::TargetResultMismatch("receiptJson"));
        }
        Ok(())
    }
}

impl<'de> Deserialize<'de> for StructureReceiptDto {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(
            remote = "StructureReceiptDto",
            rename_all = "camelCase",
            deny_unknown_fields
        )]
        struct Record {
            run_id: String,
            attempt_id: String,
            receipt_id: String,
            receipt_json: String,
        }
        let receipt = Record::deserialize(deserializer)?;
        receipt.validate().map_err(serde::de::Error::custom)?;
        Ok(receipt)
    }
}
