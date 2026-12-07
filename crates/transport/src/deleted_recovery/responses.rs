use domain::deleted_recovery as model;
use prost::Message;

use crate::{proto::meow::recovery::deleted::v1 as wire, CommandError};

use super::records;

pub fn list_response(result: Result<model::DeletedRecoveryPage, CommandError>) -> Vec<u8> {
    use wire::list_deleted_recoveries_response::Result;
    wire::ListDeletedRecoveriesResponse {
        result: Some(match result {
            Ok(value) => Result::Value(wire::DeletedRecoveryPage {
                scan: Some(records::scan(value.scan)),
                recoveries: value
                    .recoveries
                    .into_iter()
                    .map(records::recovery)
                    .collect(),
                offset: value.offset,
                limit: value.limit,
                total: value.total,
            }),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn hash_response(result: Result<model::DeletedRecoveryHashSearch, CommandError>) -> Vec<u8> {
    use wire::search_deleted_recoveries_by_hash_response::Result;
    wire::SearchDeletedRecoveriesByHashResponse {
        result: Some(match result {
            Ok(value) => Result::Value(wire::DeletedRecoveryHashSearch {
                algorithm: match value.algorithm {
                    model::RecoveryHashAlgorithm::Md5 => wire::RecoveryHashAlgorithm::Md5,
                    model::RecoveryHashAlgorithm::Sha1 => wire::RecoveryHashAlgorithm::Sha1,
                    model::RecoveryHashAlgorithm::Sha256 => wire::RecoveryHashAlgorithm::Sha256,
                } as i32,
                normalized_hash: value.normalized_hash,
                matches: value.matches.into_iter().map(records::recovery).collect(),
            }),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn run_response(result: Result<model::DeletedRecoveryRun, CommandError>) -> Vec<u8> {
    use wire::run_deleted_recovery_response::Result;
    wire::RunDeletedRecoveryResponse {
        result: Some(match result {
            Ok(value) => Result::Value(wire::DeletedRecoveryRun {
                data_source_id: value.data_source_id,
                scans: value.scans.into_iter().map(records::scan).collect(),
                failures: value
                    .failures
                    .into_iter()
                    .map(|value| wire::DeletedRecoveryFailure {
                        partition_index: value.partition_index,
                        filesystem_type: value.filesystem_type,
                        code: value.code,
                        message: value.message,
                    })
                    .collect(),
            }),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn range_response(result: Result<model::DeletedRecoveryContentRange, CommandError>) -> Vec<u8> {
    use wire::read_deleted_recovery_range_response::Result;
    wire::ReadDeletedRecoveryRangeResponse {
        result: Some(match result {
            Ok(value) => Result::Value(wire::DeletedRecoveryContentRange {
                recovery_id: value.recovery_id,
                offset: value.offset,
                data: value.data,
                bytes_read: value.bytes_read,
                declared_size: value.declared_size,
                eof: value.eof,
                verified_range_ordinals: value.verified_range_ordinals,
            }),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn export_response(result: Result<model::DeletedRecoveryExport, CommandError>) -> Vec<u8> {
    use wire::export_deleted_recovery_response::Result;
    wire::ExportDeletedRecoveryResponse {
        result: Some(match result {
            Ok(value) => Result::Value(wire::DeletedRecoveryExport {
                recovery_id: value.recovery_id,
                bytes_written: value.bytes_written,
                sha256: value.sha256,
            }),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}
