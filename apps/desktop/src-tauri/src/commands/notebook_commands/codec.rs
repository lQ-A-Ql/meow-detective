mod citations;
mod steps;

pub(super) use citations::{citation_response, citation_target};
pub(super) use steps::steps_response;

use prost::Message;
use transport::{proto::meow::notebook::v1 as wire, CommandError};

pub(super) fn entry_type(value: i32) -> Result<domain::NotebookEntryType, CommandError> {
    match wire::EntryType::try_from(value) {
        Ok(wire::EntryType::Observation) => Ok(domain::NotebookEntryType::Observation),
        Ok(wire::EntryType::Hypothesis) => Ok(domain::NotebookEntryType::Hypothesis),
        Ok(wire::EntryType::Finding) => Ok(domain::NotebookEntryType::Finding),
        Ok(wire::EntryType::ActionItem) => Ok(domain::NotebookEntryType::ActionItem),
        Ok(wire::EntryType::Conclusion) => Ok(domain::NotebookEntryType::Conclusion),
        _ => Err(CommandError::invalid_input(
            "notebook entry type is invalid",
        )),
    }
}

pub(super) fn status(value: i32) -> Result<domain::EntryStatus, CommandError> {
    match wire::EntryStatus::try_from(value) {
        Ok(wire::EntryStatus::Draft) => Ok(domain::EntryStatus::Draft),
        Ok(wire::EntryStatus::Reviewed) => Ok(domain::EntryStatus::Reviewed),
        Ok(wire::EntryStatus::Final) => Ok(domain::EntryStatus::Final),
        _ => Err(CommandError::invalid_input(
            "notebook entry status is invalid",
        )),
    }
}

fn entry(value: domain::NotebookEntry) -> wire::Entry {
    wire::Entry {
        id: value.id,
        case_id: value.case_id,
        parent_id: value.parent_id,
        author: value.author,
        entry_type: match value.entry_type {
            domain::NotebookEntryType::Observation => wire::EntryType::Observation,
            domain::NotebookEntryType::Hypothesis => wire::EntryType::Hypothesis,
            domain::NotebookEntryType::Finding => wire::EntryType::Finding,
            domain::NotebookEntryType::ActionItem => wire::EntryType::ActionItem,
            domain::NotebookEntryType::Conclusion => wire::EntryType::Conclusion,
        } as i32,
        title: value.title,
        body_markdown: value.body_markdown,
        tags: value.tags,
        status: match value.status {
            domain::EntryStatus::Draft => wire::EntryStatus::Draft,
            domain::EntryStatus::Reviewed => wire::EntryStatus::Reviewed,
            domain::EntryStatus::Final => wire::EntryStatus::Final,
        } as i32,
        created_at: value.created_at,
        updated_at: value.updated_at,
    }
}

pub(super) fn entry_response(result: Result<domain::NotebookEntry, CommandError>) -> Vec<u8> {
    use wire::entry_response::Result;
    wire::EntryResponse {
        result: Some(match result {
            Ok(value) => Result::Value(entry(value)),
            Err(error) => Result::Error(transport::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub(super) fn entries_response(
    result: Result<
        app_services::notebook_service::NotebookPage<domain::NotebookEntry>,
        CommandError,
    >,
) -> Vec<u8> {
    use wire::entry_list_response::Result;
    wire::EntryListResponse {
        result: Some(match result {
            Ok(value) => Result::Value(wire::EntryList {
                entries: value.items.into_iter().map(entry).collect(),
                next_cursor: value.next_cursor,
            }),
            Err(error) => Result::Error(transport::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

#[cfg(test)]
#[path = "../../../tests/unit/commands/notebook_proto.rs"]
mod tests;
