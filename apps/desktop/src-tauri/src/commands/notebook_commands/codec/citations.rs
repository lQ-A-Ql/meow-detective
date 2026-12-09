use domain::notebook::CitationTarget;
use prost::Message;
use transport::{proto::meow::notebook::citations::v1 as wire, CommandError};

pub(in super::super) fn citation_target(
    value: Option<&wire::CitationTarget>,
) -> Result<CitationTarget, CommandError> {
    use wire::citation_target::Value;
    let value = value
        .and_then(|value| value.value.as_ref())
        .ok_or_else(|| CommandError::invalid_input("citation target is required"))?;
    Ok(match value {
        Value::Evidence(reference) => CitationTarget::Evidence(
            transport::evidence_reference::from_proto(reference)
                .map_err(|error| CommandError::invalid_input(error.to_string()))?,
        ),
        Value::EntityId(id) => CitationTarget::Entity(id.clone()),
        Value::LeadId(id) => CitationTarget::Lead(id.clone()),
        Value::NotebookEntryId(id) => CitationTarget::NotebookEntry(id.clone()),
    })
}

fn target(value: CitationTarget) -> Result<wire::CitationTarget, CommandError> {
    use wire::citation_target::Value;
    Ok(wire::CitationTarget {
        value: Some(match value {
            CitationTarget::Evidence(reference) => Value::Evidence(
                transport::evidence_reference::to_proto(&reference)
                    .map_err(|error| CommandError::internal(error.to_string()))?,
            ),
            CitationTarget::Entity(id) => Value::EntityId(id),
            CitationTarget::Lead(id) => Value::LeadId(id),
            CitationTarget::NotebookEntry(id) => Value::NotebookEntryId(id),
        }),
    })
}

pub(in super::super) fn citation_response(
    result: Result<domain::EvidenceCitation, CommandError>,
) -> Vec<u8> {
    use wire::citation_response::Result;
    let result = result.and_then(|value| {
        Ok(wire::Citation {
            id: value.id,
            entry_id: value.entry_id,
            target: Some(target(value.target)?),
            display_label: value.display_label,
            snippet: value.snippet,
            cited_at: value.cited_at,
        })
    });
    wire::CitationResponse {
        result: Some(match result {
            Ok(value) => Result::Value(value),
            Err(error) => Result::Error(transport::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}
