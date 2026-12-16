use persistence_sqlite::{DbError, DbResult};

use super::{
    CleanAnalysisCandidateScan, CompleteAnalysisCandidateScan, DiagnosticAnalysisCandidateScan,
};

pub(super) fn decode_scan(value: &str) -> DbResult<CleanAnalysisCandidateScan> {
    let value: serde_json::Value = serde_json::from_str(value).map_err(|error| {
        DbError::System(format!(
            "decode analysis candidate scan checkpoint: {error}"
        ))
    })?;
    Ok(CleanAnalysisCandidateScan {
        source_object_id: json_string(&value, "sourceObjectId")?,
        capability_key: json_string(&value, "capabilityKey")?,
        extractor_version: json_string(&value, "extractorVersion")?,
        source_size: json_source_size(&value)?,
        content_identity: optional_json_string(&value, "contentIdentity"),
    })
}

pub(super) fn encode_scan(scan: &CleanAnalysisCandidateScan) -> String {
    serde_json::json!({
        "sourceObjectId": scan.source_object_id,
        "capabilityKey": scan.capability_key,
        "extractorVersion": scan.extractor_version,
        "sourceSize": scan.source_size,
        "contentIdentity": scan.content_identity,
    })
    .to_string()
}

pub(super) fn decode_diagnostic_scan(value: &str) -> DbResult<DiagnosticAnalysisCandidateScan> {
    let value: serde_json::Value = serde_json::from_str(value).map_err(|error| {
        DbError::System(format!(
            "decode analysis candidate diagnostic checkpoint: {error}"
        ))
    })?;
    let warnings = json_warnings(&value)?;
    if warnings.is_empty() {
        return Err(DbError::System(
            "analysis candidate diagnostic checkpoint has no warnings".to_string(),
        ));
    }
    Ok(DiagnosticAnalysisCandidateScan {
        source_object_id: json_string(&value, "sourceObjectId")?,
        capability_key: json_string(&value, "capabilityKey")?,
        extractor_version: json_string(&value, "extractorVersion")?,
        source_size: json_source_size(&value)?,
        content_identity: optional_json_string(&value, "contentIdentity"),
        warnings,
        diagnostic_counts: json_diagnostic_counts(&value)?,
    })
}

pub(super) fn encode_diagnostic_scan(scan: &DiagnosticAnalysisCandidateScan) -> String {
    serde_json::json!({
        "sourceObjectId": scan.source_object_id,
        "capabilityKey": scan.capability_key,
        "extractorVersion": scan.extractor_version,
        "sourceSize": scan.source_size,
        "contentIdentity": scan.content_identity,
        "warnings": scan.warnings,
        "diagnosticCounts": scan.diagnostic_counts,
    })
    .to_string()
}

pub(super) fn decode_complete_scan(value: &str) -> DbResult<CompleteAnalysisCandidateScan> {
    let value: serde_json::Value = serde_json::from_str(value).map_err(|error| {
        DbError::System(format!(
            "decode complete analysis candidate checkpoint: {error}"
        ))
    })?;
    Ok(CompleteAnalysisCandidateScan {
        source_object_id: json_string(&value, "sourceObjectId")?,
        capability_key: json_string(&value, "capabilityKey")?,
        extractor_version: json_string(&value, "extractorVersion")?,
        source_size: json_source_size(&value)?,
        content_identity: optional_json_string(&value, "contentIdentity"),
        artifact_count: json_u64(&value, "artifactCount")?,
        timeline_event_count: json_u64(&value, "timelineEventCount")?,
        output_digest: json_string(&value, "outputDigest")?,
        warnings: json_warnings(&value)?,
        diagnostic_counts: json_diagnostic_counts(&value)?,
    })
}

pub(super) fn encode_complete_scan(scan: &CompleteAnalysisCandidateScan) -> String {
    serde_json::json!({
        "sourceObjectId": scan.source_object_id,
        "capabilityKey": scan.capability_key,
        "extractorVersion": scan.extractor_version,
        "sourceSize": scan.source_size,
        "contentIdentity": scan.content_identity,
        "artifactCount": scan.artifact_count,
        "timelineEventCount": scan.timeline_event_count,
        "outputDigest": scan.output_digest,
        "warnings": scan.warnings,
        "diagnosticCounts": scan.diagnostic_counts,
    })
    .to_string()
}

fn json_diagnostic_counts(value: &serde_json::Value) -> DbResult<[u64; 5]> {
    serde_json::from_value(
        value.get("diagnosticCounts").cloned().ok_or_else(|| {
            DbError::System("analysis checkpoint has no diagnostic counts".into())
        })?,
    )
    .map_err(|error| DbError::System(format!("invalid checkpoint diagnostic counts: {error}")))
}

fn json_string(value: &serde_json::Value, field: &str) -> DbResult<String> {
    value
        .get(field)
        .and_then(serde_json::Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| {
            DbError::System(format!(
                "analysis candidate scan checkpoint has invalid {field}"
            ))
        })
}

fn json_source_size(value: &serde_json::Value) -> DbResult<u64> {
    json_u64(value, "sourceSize")
}

fn optional_json_string(value: &serde_json::Value, field: &str) -> String {
    value
        .get(field)
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn json_warnings(value: &serde_json::Value) -> DbResult<Vec<String>> {
    serde_json::from_value(
        value
            .get("warnings")
            .cloned()
            .ok_or_else(|| DbError::System("analysis checkpoint has no warnings field".into()))?,
    )
    .map_err(|error| DbError::System(format!("invalid checkpoint warnings: {error}")))
}

fn json_u64(value: &serde_json::Value, field: &str) -> DbResult<u64> {
    value
        .get(field)
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| {
            DbError::System(format!(
                "analysis candidate scan checkpoint has invalid {field}"
            ))
        })
}
