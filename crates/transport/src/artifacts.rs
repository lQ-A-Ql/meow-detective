use domain::artifact_query::{ArtifactQuery, ArtifactRow, FamilyCount};
use domain::QueryPage;
use prost::Message;

use crate::{proto::meow::artifacts::v1 as wire, CommandError};

pub fn artifact_request(
    value: wire::GetArtifactByIdRequest,
) -> Result<domain::evidence_lineage::EvidenceRef, CommandError> {
    let reference = value
        .artifact_ref
        .ok_or_else(|| CommandError::invalid_input("artifactRef is required"))?;
    let reference = crate::evidence_reference::from_proto(&reference)
        .map_err(|error| CommandError::invalid_input(error.to_string()))?;
    if reference.kind() != domain::evidence_lineage::EvidenceKind::Artifact {
        return Err(CommandError::invalid_input(
            "artifactRef must identify an artifact",
        ));
    }
    Ok(reference)
}

pub fn rows_request(value: wire::GetArtifactRowsRequest) -> Result<ArtifactQuery, CommandError> {
    infrastructure::paging::validate_page_offset(value.offset)
        .map_err(|error| CommandError::invalid_input(error.to_string()))?;
    let limit = value.limit.unwrap_or(100);
    if limit == 0 || limit > 500 {
        return Err(CommandError::invalid_input(
            "limit must be between 1 and 500",
        ));
    }
    if let Some(cursor) = &value.cursor {
        infrastructure::paging::validate_opaque_cursor(cursor)
            .map_err(|error| CommandError::invalid_input(error.to_string()))?;
        if value.offset != 0 {
            return Err(CommandError::invalid_input(
                "offset must be zero when cursor is provided",
            ));
        }
    }
    Ok(ArtifactQuery {
        family: value
            .family
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty()),
        offset: value.offset,
        limit,
        cursor: value.cursor,
    })
}

pub fn row(value: ArtifactRow) -> Result<wire::ArtifactRow, CommandError> {
    Ok(wire::ArtifactRow {
        id: value.id,
        artifact_type: value.artifact_type,
        title: value.title,
        summary: value.summary,
        source_object_id: value.source_object_id,
        extractor_id: value.extractor_id,
        extractor_version: value.extractor_version,
        confidence: value.confidence,
        source_attribution: value.source_attribution,
        created_at: value.created_at,
        attrs: crate::attributes::fields(value.attrs)?,
        evidence_ref: Some(
            crate::evidence_reference::to_proto(&value.evidence_ref.ok_or_else(|| {
                CommandError::internal("artifact evidence reference is required")
            })?)
            .map_err(|error| CommandError::internal(error.to_string()))?,
        ),
        origin: Some(result_origin(value.origin.ok_or_else(|| {
            CommandError::internal("artifact result origin is required")
        })?)),
        source_ref: value
            .source_ref
            .as_ref()
            .map(crate::evidence_reference::to_proto)
            .transpose()
            .map_err(|error| CommandError::internal(error.to_string()))?,
    })
}

pub(crate) fn result_origin(
    value: domain::query_page::ResultOrigin,
) -> crate::proto::meow::common::v1::ResultOrigin {
    use crate::proto::meow::common::v1 as common;
    common::ResultOrigin {
        storage_generation: value.storage_generation,
        record_revision: value.record_revision,
        publication: match value.publication {
            domain::query_page::ResultPublication::Unconfirmed => {
                common::ResultPublicationState::Unconfirmed
            }
            domain::query_page::ResultPublication::Confirmed => {
                common::ResultPublicationState::Confirmed
            }
        } as i32,
    }
}

pub fn families_response(result: Result<Vec<String>, CommandError>) -> Vec<u8> {
    use wire::get_artifact_families_response::Result;
    wire::GetArtifactFamiliesResponse {
        result: Some(match result {
            Ok(families) => Result::Value(wire::ArtifactFamilies { families }),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn rows_response(result: Result<QueryPage<ArtifactRow>, CommandError>) -> Vec<u8> {
    use wire::get_artifact_rows_response::Result;
    let result = result.and_then(|value| {
        Ok(wire::ArtifactPage {
            total: value.total,
            items: value
                .items
                .into_iter()
                .map(row)
                .collect::<std::result::Result<_, _>>()?,
            next_cursor: value.next_cursor,
        })
    });
    wire::GetArtifactRowsResponse {
        result: Some(match result {
            Ok(value) => Result::Value(value),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn row_response(result: Result<ArtifactRow, CommandError>) -> Vec<u8> {
    use wire::get_artifact_by_id_response::Result;
    wire::GetArtifactByIdResponse {
        result: Some(match result.and_then(row) {
            Ok(value) => Result::Value(Box::new(value)),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn counts_response(result: Result<Vec<FamilyCount>, CommandError>) -> Vec<u8> {
    use wire::get_artifact_family_counts_response::Result;
    wire::GetArtifactFamilyCountsResponse {
        result: Some(match result {
            Ok(counts) => Result::Value(wire::ArtifactFamilyCounts {
                counts: counts
                    .into_iter()
                    .map(|value| wire::FamilyCount {
                        family: value.family,
                        count: value.count,
                    })
                    .collect(),
            }),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}
