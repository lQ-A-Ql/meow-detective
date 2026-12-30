mod identity;
mod operation;

pub(crate) use identity::native_version;

use domain::{
    storage_range::{StorageRangePlan, StorageRangeRequest},
    structure::ByteRange,
    DataSourceId,
};
use prost::Message;

use crate::{proto::meow::infrastructure::v1 as wire, CommandError};

pub fn request(
    value: wire::GetStorageRangePlanRequest,
    active_case: &str,
) -> Result<StorageRangeRequest, CommandError> {
    if value.case_id.trim().is_empty() || value.case_id != active_case {
        return Err(CommandError::conflict("Case context changed"));
    }
    if value.source_id.trim().is_empty() || value.revision == 0 || value.length == 0 {
        return Err(CommandError::invalid_input(
            "sourceId, revision and length are required",
        ));
    }
    Ok(StorageRangeRequest {
        source_id: DataSourceId(value.source_id),
        revision: value.revision,
        range: ByteRange::new(value.start, value.length)
            .map_err(|error| CommandError::invalid_input(error.to_string()))?,
    })
}

pub fn response(result: Result<StorageRangePlan, CommandError>) -> Vec<u8> {
    use wire::get_storage_range_plan_response::Result;
    wire::GetStorageRangePlanResponse {
        result: Some(match result {
            Ok(value) => Result::Value(wire::StorageRangePlan {
                source: Some(crate::binding::revision_to_proto(&value.source)),
                plan: Some(operation::plan(value.plan)),
                domains: value.domains.map(|domains| wire::RangeDomains {
                    roots: domains.roots.into_iter().collect(),
                    shared_roots: domains.shared_roots.into_iter().collect(),
                    lost_on_failure: domains.lost_on_failure.into_iter().collect(),
                }),
            }),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}
