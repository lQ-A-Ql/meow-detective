use std::sync::Arc;

use app_services::cases::ApplicationLogRequest;
use app_services::cases::ApplicationLogSnapshot;
use infrastructure::logging::{LogDirection, LogFilter, LogLevel, LogRecord, WriterHealth};
use prost::Message;
use transport::{proto::meow::application::logs::v1 as wire, rpc, CommandError};

pub(super) fn read_request(
    request: wire::ReadLogsRequest,
) -> Result<ApplicationLogRequest, CommandError> {
    let direction = match wire::LogDirection::try_from(request.direction) {
        Ok(wire::LogDirection::Latest) => LogDirection::Latest,
        Ok(wire::LogDirection::Forward) => LogDirection::Forward,
        Ok(wire::LogDirection::Backward) => LogDirection::Backward,
        _ => return Err(CommandError::invalid_input("log direction is invalid")),
    };
    let filter = request
        .filter
        .ok_or_else(|| CommandError::invalid_input("log filter is required"))?;
    Ok(ApplicationLogRequest {
        direction,
        cursors: request.cursors,
        filter: LogFilter {
            text: filter.text,
            target: filter.target,
            case_id: filter.case_id,
            data_source_id: filter.data_source_id,
            job_id: filter.job_id,
        },
        limit_per_level: request.limit_per_level,
    })
}

pub(super) fn read_response(result: Result<ApplicationLogSnapshot, CommandError>) -> Vec<u8> {
    use wire::read_logs_response::Result;
    wire::ReadLogsResponse {
        result: Some(match result {
            Ok(value) => Result::Value(wire::LogSnapshot {
                session_id: value.session_id,
                upper_sequence: value.upper_sequence,
                pages: value
                    .pages
                    .into_iter()
                    .map(|page| wire::LogPage {
                        level: level(page.data.level),
                        records: page
                            .data
                            .records
                            .iter()
                            .map(|value| record(value))
                            .collect(),
                        forward_cursor: page.forward_cursor,
                        backward_cursor: page.backward_cursor,
                        has_more: page.data.has_more,
                        gap: page.data.gap,
                        emitted: page.data.emitted,
                        evicted: page.data.evicted,
                        truncated: page.data.truncated,
                        file_dropped: page.file_dropped,
                    })
                    .collect(),
                writer: Some(writer(value.writer)),
            }),
            Err(error) => Result::Error(rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub(super) fn record_response(result: Result<Arc<LogRecord>, CommandError>) -> Vec<u8> {
    use wire::get_log_response::Result;
    wire::GetLogResponse {
        result: Some(match result {
            Ok(value) => Result::Value(record(&value)),
            Err(error) => Result::Error(rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub(super) fn writer_response(result: Result<WriterHealth, CommandError>) -> Vec<u8> {
    use wire::reopen_log_writer_response::Result;
    wire::ReopenLogWriterResponse {
        result: Some(match result {
            Ok(value) => Result::Value(writer(value)),
            Err(error) => Result::Error(rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

fn level(value: LogLevel) -> i32 {
    match value {
        LogLevel::Info => wire::LogLevel::Info as i32,
        LogLevel::Warning => wire::LogLevel::Warning as i32,
        LogLevel::Error => wire::LogLevel::Error as i32,
    }
}

fn record(value: &LogRecord) -> wire::LogRecord {
    wire::LogRecord {
        session_id: value.session_id.clone(),
        sequence: value.sequence,
        timestamp: value.timestamp.clone(),
        level: level(value.level),
        target: value.target.clone(),
        message: value.message.clone(),
        fields: value.fields.clone().into_iter().collect(),
        thread_id: value.thread_id.clone(),
        thread_name: value.thread_name.clone(),
        truncated: value.truncated,
    }
}

fn writer(value: WriterHealth) -> wire::LogWriter {
    wire::LogWriter {
        failure: value.failure,
        failed_records: value.failed_records,
        queued_records: value.queued_records as u64,
        queued_bytes: value.queued_bytes as u64,
        written_sequence: value.written_sequence,
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/commands/application_log_proto.rs"]
mod tests;
