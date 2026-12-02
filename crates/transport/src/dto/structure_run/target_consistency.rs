use serde::Deserialize;
use serde_json::Value;

use super::{
    validation::DtoResult, StructureRunDtoError, StructureTargetDto, StructureTargetStatusDto,
};

// Remaining result fields are validated against the complete domain schema by the service.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResultFields {
    target_id: String,
    status: StructureTargetStatusDto,
    coverage: Value,
}

pub(super) fn validate(target: &StructureTargetDto) -> DtoResult {
    let result: ResultFields = serde_json::from_str(&target.result_json)
        .map_err(|_| StructureRunDtoError::InvalidJson("resultJson"))?;
    if result.target_id != target.target_id {
        return Err(StructureRunDtoError::TargetResultMismatch("targetId"));
    }
    if result.status != target.status {
        return Err(StructureRunDtoError::TargetResultMismatch("status"));
    }
    let coverage: Value = serde_json::from_str(&target.coverage_json)
        .map_err(|_| StructureRunDtoError::InvalidJson("coverageJson"))?;
    if !coverage.is_object() || !integer_numbers(&coverage) {
        return Err(StructureRunDtoError::InvalidJson("coverageJson"));
    }
    if !result.coverage.is_object() || !integer_numbers(&result.coverage) {
        return Err(StructureRunDtoError::InvalidJson("resultJson"));
    }
    if coverage != result.coverage {
        return Err(StructureRunDtoError::TargetResultMismatch("coverageJson"));
    }
    Ok(())
}

fn integer_numbers(value: &Value) -> bool {
    match value {
        Value::Number(number) => number.is_i64() || number.is_u64(),
        Value::Array(values) => values.iter().all(integer_numbers),
        Value::Object(fields) => fields.values().all(integer_numbers),
        _ => true,
    }
}
