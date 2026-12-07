use domain::file_classification as model;
use prost::Message;

use crate::{proto::meow::analysis::classification::v1 as wire, CommandError};

pub fn board(
    value: model::FileClassificationBoard,
) -> Result<wire::FileClassificationBoard, CommandError> {
    Ok(wire::FileClassificationBoard {
        status: value.status,
        generated_at: value.generated_at,
        total_files: value.total_files,
        total_size: value.total_size,
        magic_classified_count: value.magic_classified_count,
        metadata_classified_count: value.metadata_classified_count,
        groups: value
            .groups
            .into_iter()
            .map(group)
            .collect::<Result<_, _>>()?,
        warnings: value.warnings,
    })
}

fn group(value: model::ClassificationGroup) -> Result<wire::ClassificationGroup, CommandError> {
    Ok(wire::ClassificationGroup {
        category: value.category,
        display_name: value.display_name,
        file_count: value.file_count,
        total_size: value.total_size,
        subcategories: value
            .subcategories
            .into_iter()
            .map(subcategory)
            .collect::<Result<_, _>>()?,
    })
}

fn subcategory(
    value: model::ClassificationSubcategory,
) -> Result<wire::ClassificationSubcategory, CommandError> {
    Ok(wire::ClassificationSubcategory {
        name: value.name,
        file_count: value.file_count,
        total_size: value.total_size,
        files: value
            .files
            .into_iter()
            .map(file)
            .collect::<Result<_, _>>()?,
        truncated: value.truncated,
    })
}

fn file(value: model::ClassifiedFile) -> Result<wire::ClassifiedFile, CommandError> {
    Ok(wire::ClassifiedFile {
        file_id: value.file_id,
        evidence_ref: Some(
            crate::evidence_reference::to_proto(&value.evidence_ref)
                .map_err(|error| CommandError::internal(error.to_string()))?,
        ),
        name: value.name,
        path: value.path,
        size: value.size,
        magic_type: value.magic_type,
        classification_source: value.classification_source,
    })
}

pub fn response(result: Result<model::FileClassificationBoard, CommandError>) -> Vec<u8> {
    use wire::get_file_classification_board_response::Result;
    wire::GetFileClassificationBoardResponse {
        result: Some(match result.and_then(board) {
            Ok(value) => Result::Value(value),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}
