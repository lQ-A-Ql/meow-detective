mod support;

use domain::evidence_lineage::{
    EvidenceAvailability, EvidenceRef, EvidenceScope, ExecutionEvidenceLink,
};
use persistence_sqlite::repositories::evidence_lineage_repo::AssertionVersionRecord;
use serde::{de::DeserializeOwned, Serialize};
use transport::dto::evidence_lineage::{
    EvidenceLineageAvailabilityDto, EvidenceLineageExecutionSummaryDto,
    EvidenceLineageFactSummaryDto, EvidenceLineageGapDto, EvidenceLineageNodeSummaryDto,
    EvidenceLineageRangeDto, EvidenceLineageReferenceDto, EvidenceLineageScopeDto,
};

use super::{EvidenceLineageQueryError as Error, Result};

pub(super) use support::project as support;

pub(super) fn reference(value: &EvidenceRef) -> Result<EvidenceLineageReferenceDto> {
    let source = value.source();
    let result = EvidenceLineageReferenceDto {
        reference_json: super::projection::json(value)?,
        kind: enum_value(value.kind())?,
        case_id: value.case_id().into(),
        source_id: source.map(|source| source.source_id.clone()),
        revision: source.map(|source| source.revision.to_string()),
        generation: value.generation().map(|value| value.generation().into()),
        local_id: value.local_id().map(str::to_owned),
        observation_id: value.observation_id().map(|value| value.0.clone()),
        object_version_id: value.object_version_id().map(|value| value.0.clone()),
        assertion_version_id: value
            .assertion_identity()
            .map(|identity| identity.version_id().into()),
        receipt_id: value.receipt_ref().map(|receipt| receipt.id().into()),
    };
    result.validate().map_err(|_| Error::InvalidStoredRecord)?;
    Ok(result)
}

pub(super) fn scope(value: &EvidenceScope) -> Result<EvidenceLineageScopeDto> {
    let result = EvidenceLineageScopeDto {
        space: enum_value(value.kind())?,
        target_size: value
            .ranges()
            .map(|ranges| ranges.target_size().to_string()),
        ranges: value
            .ranges()
            .map(|ranges| {
                ranges
                    .ranges()
                    .iter()
                    .map(|range| EvidenceLineageRangeDto {
                        start: range.start().to_string(),
                        length: range.length().to_string(),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        name: value.name().map(str::to_owned),
        selector_sha256: value.selector_sha256().map(str::to_owned),
    };
    result.validate().map_err(|_| Error::InvalidStoredRecord)?;
    Ok(result)
}

pub(super) fn node(
    subject: &EvidenceRef,
    availability: &EvidenceAvailability,
) -> Result<EvidenceLineageNodeSummaryDto> {
    let availability = if availability.is_available() {
        EvidenceLineageAvailabilityDto::Available
    } else {
        EvidenceLineageAvailabilityDto::Unavailable {
            gaps: availability
                .gaps()
                .iter()
                .map(|gap| {
                    Ok(EvidenceLineageGapDto {
                        subject: reference(gap.subject())?,
                        reason: enum_value(gap.reason())?,
                    })
                })
                .collect::<Result<_>>()?,
        }
    };
    let result = EvidenceLineageNodeSummaryDto {
        reference: reference(subject)?,
        availability,
    };
    result.validate().map_err(|_| Error::InvalidStoredRecord)?;
    Ok(result)
}

pub(super) fn fact(record: &AssertionVersionRecord) -> Result<EvidenceLineageFactSummaryDto> {
    let value = record.version.definition();
    let result = EvidenceLineageFactSummaryDto {
        subject: reference(&value.subject)?,
        predicate: value.predicate.clone(),
        confidence: enum_value(value.confidence)?,
        scope: scope(&value.scope)?,
        native_versions: value
            .native_versions
            .iter()
            .map(super::projection::json)
            .collect::<Result<_>>()?,
        assessment_rule: value.assessment_rule.clone(),
        parser_id: value.parser_id.clone(),
        parser_version: value.parser_version.clone(),
        policy_version: value.policy_version.clone(),
    };
    result.validate().map_err(|_| Error::InvalidStoredRecord)?;
    Ok(result)
}

pub(super) fn execution(
    link: &ExecutionEvidenceLink,
) -> Result<EvidenceLineageExecutionSummaryDto> {
    let verification = link.verification();
    let result = EvidenceLineageExecutionSummaryDto {
        link_id: link.id().into(),
        subject: reference(link.subject())?,
        run_id: link.run_id().into(),
        work_key: link.work_key().into(),
        attempt_id: link.attempt().attempt_id.clone(),
        receipt_id: verification.receipt().id().into(),
        verification_kind: enum_value(verification.kind())?,
        scope: scope(verification.scope())?,
        coverage: verification
            .coverage()
            .map(crate::structure_run_query_service::coverage_summary::project)
            .transpose()
            .map_err(|_| Error::InvalidStoredRecord)?,
    };
    result.validate().map_err(|_| Error::InvalidStoredRecord)?;
    Ok(result)
}

pub(super) fn enum_value<T: Serialize, U: DeserializeOwned>(value: T) -> Result<U> {
    serde_json::from_value(serde_json::to_value(value).map_err(|_| Error::InvalidStoredRecord)?)
        .map_err(|_| Error::InvalidStoredRecord)
}
