use app_services::evidence::RecoveryDisposition;
use app_services::evidence::StorageRecoveryReport;
use prost::Message;
use transport::{proto::meow::storage::recovery::v1 as wire, CommandError};

pub(super) fn repair_request(
    value: wire::RepairStorageOperationRequest,
) -> Result<wire::RepairStorageOperationRequest, CommandError> {
    if value.operation_id.trim().is_empty() || value.reason.trim().is_empty() {
        return Err(CommandError::invalid_input(
            "operationId and reason are required",
        ));
    }
    Ok(value)
}

fn disposition(value: RecoveryDisposition) -> wire::StorageRecoveryDisposition {
    match value {
        RecoveryDisposition::Ready => wire::StorageRecoveryDisposition::Ready,
        RecoveryDisposition::RecoveryRequired => wire::StorageRecoveryDisposition::RecoveryRequired,
        RecoveryDisposition::RepairRequired => wire::StorageRecoveryDisposition::RepairRequired,
    }
}

pub(super) fn report_response(result: Result<StorageRecoveryReport, CommandError>) -> Vec<u8> {
    use wire::get_storage_recovery_report_response::Result;
    wire::GetStorageRecoveryReportResponse {
        result: Some(match result {
            Ok(report) => Result::Value(wire::StorageRecoveryReport {
                disposition: disposition(report.disposition) as i32,
                items: report
                    .items
                    .into_iter()
                    .map(|item| wire::StorageRecoveryItem {
                        operation_id: item.operation_id,
                        source_id: item.source_id,
                        disposition: disposition(item.disposition) as i32,
                        state: item.state.map(|state| format!("{state:?}")),
                        detail: item.detail,
                    })
                    .collect(),
            }),
            Err(error) => Result::Error(transport::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub(super) fn repair_response(result: Result<(), CommandError>) -> Vec<u8> {
    use wire::repair_storage_operation_response::Result;
    wire::RepairStorageOperationResponse {
        result: Some(match result {
            Ok(()) => Result::Value(wire::RepairedStorageOperation {}),
            Err(error) => Result::Error(transport::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}
