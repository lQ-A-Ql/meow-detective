use prost::Message;
use std::path::PathBuf;

use crate::{proto::meow::cases::v1 as wire, CommandError};

pub fn case_root(value: String) -> Result<PathBuf, CommandError> {
    if value.trim().is_empty() || value.contains('\0') {
        return Err(CommandError::invalid_input("caseRoot is required"));
    }
    Ok(PathBuf::from(value))
}

pub fn case_name(value: String) -> Result<String, CommandError> {
    if value.trim().is_empty() {
        return Err(CommandError::invalid_input("name is required"));
    }
    Ok(value)
}

pub fn source_id(value: String) -> Result<String, CommandError> {
    if value.trim().is_empty() {
        return Err(CommandError::invalid_input("dataSourceId is required"));
    }
    Ok(value)
}

pub fn summary(value: domain::CaseMeta) -> wire::CaseSummary {
    wire::CaseSummary {
        id: value.id.0,
        name: value.name,
        number: value.number,
        examiner: value.examiner,
        created_at: value.created_at.to_rfc3339(),
        updated_at: value.updated_at.to_rfc3339(),
    }
}

pub fn create_response(result: Result<domain::CaseMeta, CommandError>) -> Vec<u8> {
    use wire::create_case_response::Result;
    wire::CreateCaseResponse {
        result: Some(match result {
            Ok(value) => Result::Value(summary(value)),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn open_response(result: Result<domain::CaseMeta, CommandError>) -> Vec<u8> {
    use wire::open_case_response::Result;
    wire::OpenCaseResponse {
        result: Some(match result {
            Ok(value) => Result::Value(summary(value)),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn current_response(result: Result<Option<domain::CaseMeta>, CommandError>) -> Vec<u8> {
    use wire::get_current_case_response::Result;
    wire::GetCurrentCaseResponse {
        result: Some(match result {
            Ok(value) => Result::Value(wire::CurrentCase {
                current: value.map(summary),
            }),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn close_response(result: Result<(), CommandError>) -> Vec<u8> {
    use wire::close_case_response::Result;
    wire::CloseCaseResponse {
        result: Some(match result {
            Ok(()) => Result::Value(wire::OperationCompleted {}),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn delete_response(result: Result<(), CommandError>) -> Vec<u8> {
    use wire::delete_case_response::Result;
    wire::DeleteCaseResponse {
        result: Some(match result {
            Ok(()) => Result::Value(wire::OperationCompleted {}),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn delete_source_response(result: Result<wire::DataSourceDeleted, CommandError>) -> Vec<u8> {
    use wire::delete_data_source_response::Result;
    wire::DeleteDataSourceResponse {
        result: Some(match result {
            Ok(value) => Result::Value(value),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}
