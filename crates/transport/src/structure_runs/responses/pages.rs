use super::super::{bootstrap, coverage, failures, planning, primitives};
use crate::{
    proto::meow::structure::{
        activities::v1 as activities, events::v1 as events, query::v1 as query,
        targets::v1 as targets,
    },
    CommandError,
};
use domain::structure_query as model;
use prost::Message;

fn target(value: &model::StructureTarget) -> Result<targets::StructureTarget, CommandError> {
    let result = &value.result;
    Ok(targets::StructureTarget {
        result: Some(targets::TargetResult {
            target_id: result.target_id.clone(),
            status: primitives::target_status(result.status) as i32,
            required_capabilities: result
                .required_capabilities
                .iter()
                .map(|value| primitives::capability(*value) as i32)
                .collect(),
            coverage: Some(coverage::output(&result.coverage)),
            evidence_ids: result.evidence_ids.iter().cloned().collect(),
            error: result.error.as_ref().map(failures::target),
        }),
        lineage_subjects: references(&value.lineage_subjects)?,
        source_lineage_subjects: references(&value.source_lineage_subjects)?,
        complete: result
            .coverage
            .is_complete()
            .map_err(|error| CommandError::internal(error.to_string()))?,
        has_proven_portion: result
            .coverage
            .has_proven_portion()
            .map_err(|error| CommandError::internal(error.to_string()))?,
    })
}

fn references(
    values: &[domain::evidence_lineage::EvidenceRef],
) -> Result<Vec<crate::proto::meow::evidence::v1::EvidenceRef>, CommandError> {
    values
        .iter()
        .map(|value| {
            crate::evidence_reference::to_proto(value)
                .map_err(|error| CommandError::internal(error.to_string()))
        })
        .collect()
}

fn activity(value: &model::StructureActivity) -> activities::StructureActivity {
    activities::StructureActivity {
        work_key: value.work_key.clone(),
        attempt_id: value.attempt_id.clone(),
        target_id: value.target_id.clone(),
        state: primitives::activity_state(value.state) as i32,
        dependencies: value.dependencies.clone(),
        input_capability_ids: value.input_capability_ids.clone(),
        plan: Some(planning::output(&value.plan)),
        output_receipt: value.output_receipt.clone(),
        result: value.result.as_ref().map(bootstrap::output),
        error: value.error.as_ref().map(failures::target),
    }
}

fn snapshot<T>(value: &model::RunPage<T>) -> query::PageSnapshot {
    query::PageSnapshot {
        case_id: value.case_id.clone(),
        run_id: value.run_id.clone(),
        attempt_id: value.attempt_id.clone(),
        query_version: value.query_version.clone(),
        event_sequence: value.event_sequence,
        next_cursor: value.next_cursor.clone(),
    }
}

fn field_bytes(length: usize) -> usize {
    1 + prost::encoding::encoded_len_varint(length as u64) + length
}

fn response_bytes<T>(value: &model::RunPage<T>, entries_bytes: usize) -> usize {
    field_bytes(field_bytes(snapshot(value).encoded_len()) + entries_bytes)
}

pub fn target_sizing() -> model::RunPageSizing<model::StructureTarget> {
    model::RunPageSizing {
        entry_bytes: |value| {
            target(value)
                .map(|value| field_bytes(value.encoded_len()))
                .map_err(|_| model::RunQueryInputError::Field("target"))
        },
        response_bytes,
    }
}

pub fn activity_sizing() -> model::RunPageSizing<model::StructureActivity> {
    model::RunPageSizing {
        entry_bytes: |value| Ok(field_bytes(activity(value).encoded_len())),
        response_bytes,
    }
}

pub fn event_sizing() -> model::RunPageSizing<model::RunEvent> {
    model::RunPageSizing {
        entry_bytes: |value| {
            Ok(field_bytes(
                super::super::events::output(value).encoded_len(),
            ))
        },
        response_bytes,
    }
}

pub fn targets_response(
    result: Result<model::RunPage<model::StructureTarget>, CommandError>,
) -> Vec<u8> {
    use targets::target_page_response::Result;
    let result = result.and_then(|value| {
        Ok(targets::TargetPage {
            snapshot: Some(snapshot(&value)),
            entries: value
                .entries
                .iter()
                .map(target)
                .collect::<std::result::Result<_, _>>()?,
        })
    });
    targets::TargetPageResponse {
        result: Some(match result {
            Ok(value) => Result::Value(value),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn activities_response(
    result: Result<model::RunPage<model::StructureActivity>, CommandError>,
) -> Vec<u8> {
    use activities::activity_page_response::Result;
    activities::ActivityPageResponse {
        result: Some(match result {
            Ok(value) => Result::Value(activities::ActivityPage {
                snapshot: Some(snapshot(&value)),
                entries: value.entries.iter().map(activity).collect(),
            }),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn events_response(result: Result<model::RunPage<model::RunEvent>, CommandError>) -> Vec<u8> {
    use events::event_page_response::Result;
    events::EventPageResponse {
        result: Some(match result {
            Ok(value) => Result::Value(events::EventPage {
                snapshot: Some(snapshot(&value)),
                entries: value
                    .entries
                    .iter()
                    .map(super::super::events::output)
                    .collect(),
            }),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}
