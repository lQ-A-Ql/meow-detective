use infrastructure::logging::{LogDirection, LogFilter, LogLevel, LogRuntime};
use infrastructure::paging::{decode_opaque_cursor, encode_opaque_cursor};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use transport::CommandError;
mod model;
pub use model::{ApplicationLogPage, ApplicationLogRequest, ApplicationLogSnapshot};

#[derive(Clone)]
pub struct ApplicationLogService {
    runtime: LogRuntime,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LogCursor {
    session_id: String,
    level: u8,
    filter_digest: String,
    direction: u8,
    sequence: u64,
}

impl ApplicationLogService {
    pub fn new(runtime: LogRuntime) -> Self {
        Self { runtime }
    }

    pub fn read(
        &self,
        request: ApplicationLogRequest,
    ) -> Result<ApplicationLogSnapshot, CommandError> {
        validate(&request)?;
        let filter_digest = filter_digest(&request.filter);
        let mut positions = [None; 3];
        for value in &request.cursors {
            let cursor: LogCursor = decode_opaque_cursor(value)
                .map_err(|_| CommandError::invalid_input("invalid application log cursor"))?;
            let index = usize::from(cursor.level);
            if cursor.session_id != self.runtime.session_id()
                || cursor.filter_digest != filter_digest
                || cursor.direction != direction_id(request.direction)
                || positions.get(index).is_none_or(Option::is_some)
            {
                return Err(CommandError::invalid_input(
                    "application log cursor context changed",
                ));
            }
            positions[index] = Some(cursor.sequence);
        }
        if request.direction != LogDirection::Latest && positions.contains(&None) {
            return Err(CommandError::invalid_input(
                "each log level requires a cursor",
            ));
        }
        let snapshot = self
            .runtime
            .read(infrastructure::logging::LogQuery {
                direction: request.direction,
                positions,
                filter: request.filter,
                limit_per_level: request.limit_per_level as usize,
            })
            .map_err(|error| CommandError::invalid_input(error.to_string()))?;
        let pages = snapshot
            .pages
            .into_iter()
            .enumerate()
            .map(|(index, page)| {
                Ok(ApplicationLogPage {
                    forward_cursor: self.cursor(
                        page.level,
                        page.forward,
                        &filter_digest,
                        LogDirection::Forward,
                    )?,
                    backward_cursor: self.cursor(
                        page.level,
                        page.backward,
                        &filter_digest,
                        LogDirection::Backward,
                    )?,
                    file_dropped: snapshot.writer.dropped[index],
                    data: page,
                })
            })
            .collect::<Result<Vec<_>, CommandError>>()?;
        Ok(ApplicationLogSnapshot {
            session_id: snapshot.session_id,
            upper_sequence: snapshot.upper_sequence,
            pages,
            writer: snapshot.writer,
        })
    }

    pub fn record(
        &self,
        session_id: &str,
        sequence: u64,
    ) -> Result<std::sync::Arc<infrastructure::logging::LogRecord>, CommandError> {
        if session_id != self.runtime.session_id() {
            return Err(CommandError::invalid_input(
                "application log session changed",
            ));
        }
        self.runtime
            .record(sequence)
            .map_err(|_| CommandError::invalid_input("application log record has expired"))
    }

    pub fn reopen_writer(&self) -> Result<infrastructure::logging::WriterHealth, CommandError> {
        self.runtime
            .reopen_writer()
            .map_err(|_| CommandError::internal("application log writer could not reopen"))?;
        Ok(self.runtime.health())
    }

    fn cursor(
        &self,
        level: LogLevel,
        sequence: u64,
        filter_digest: &str,
        direction: LogDirection,
    ) -> Result<String, CommandError> {
        encode_opaque_cursor(&LogCursor {
            session_id: self.runtime.session_id().to_owned(),
            level: match level {
                LogLevel::Info => 0,
                LogLevel::Warning => 1,
                LogLevel::Error => 2,
            },
            filter_digest: filter_digest.to_owned(),
            direction: direction_id(direction),
            sequence,
        })
        .map_err(|_| CommandError::internal("application log cursor could not be encoded"))
    }
}

fn filter_digest(filter: &LogFilter) -> String {
    let bytes = serde_json::to_vec(&(
        &filter.text,
        &filter.target,
        &filter.case_id,
        &filter.data_source_id,
        &filter.job_id,
    ))
    .expect("application log filter serialization");
    hex::encode(Sha256::digest(bytes))
}

fn direction_id(direction: LogDirection) -> u8 {
    match direction {
        LogDirection::Latest => 0,
        LogDirection::Forward => 1,
        LogDirection::Backward => 2,
    }
}

fn validate(request: &ApplicationLogRequest) -> Result<(), CommandError> {
    if request.limit_per_level == 0
        || request.limit_per_level > 100
        || request.cursors.len() > 3
        || request.cursors.iter().any(|cursor| cursor.len() > 4096)
        || [
            &request.filter.text,
            &request.filter.target,
            &request.filter.case_id,
            &request.filter.data_source_id,
            &request.filter.job_id,
        ]
        .iter()
        .any(|value| value.len() > 256)
    {
        return Err(CommandError::invalid_input(
            "application log request exceeds its budget",
        ));
    }
    Ok(())
}
