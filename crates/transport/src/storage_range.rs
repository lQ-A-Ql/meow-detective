use crate::{
    dto::{StorageRangePlanDto, StorageRangePlanRequestDto},
    proto::meow::infrastructure::v1 as wire,
    CommandError,
};
use prost::Message;

pub fn request(
    value: wire::GetStorageRangePlanRequest,
    active_case: &str,
) -> Result<StorageRangePlanRequestDto, CommandError> {
    if value.case_id.trim().is_empty() || value.case_id != active_case {
        return Err(CommandError::invalid_input(
            "storage range request belongs to a different case",
        ));
    }
    if value.source_id.trim().is_empty() || value.length == 0 {
        return Err(CommandError::invalid_input(
            "sourceId and length are required",
        ));
    }
    Ok(StorageRangePlanRequestDto {
        source_id: value.source_id,
        start: value.start.to_string(),
        length: value.length.to_string(),
    })
}

pub fn response(result: Result<StorageRangePlanDto, CommandError>) -> Vec<u8> {
    use wire::get_storage_range_plan_response::Result;
    let result = result.and_then(|value| {
        let source_revision = value
            .source_revision
            .parse()
            .map_err(|_| CommandError::internal("storage range revision is not decimal"))?;
        Ok((value, source_revision))
    });
    wire::GetStorageRangePlanResponse {
        result: Some(match result {
            Ok((value, source_revision)) => Result::Value(wire::StorageRangePlan {
                source_id: value.source_id,
                source_revision,
                plan_json: value.plan_json,
            }),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}
