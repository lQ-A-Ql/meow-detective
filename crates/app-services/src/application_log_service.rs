use domain::error::{ErrorCategory, ServiceErrorCategory};
use infrastructure::logging::{LogDirection, LogFilter, LogLevel, LogRuntime};
use infrastructure::paging::{decode_opaque_cursor, encode_opaque_cursor};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
mod model;
pub use model::{ApplicationLogPage, ApplicationLogRequest, ApplicationLogSnapshot};

#[derive(Debug, thiserror::Error)]
pub enum ApplicationLogError {
    #[error("{0}")]
    InvalidInput(String),
    #[error("application log writer could not reopen")]
    WriterReopenFailed,
    #[error("application log cursor could not be encoded")]
    CursorEncodeFailed,
}

impl ServiceErrorCategory for ApplicationLogError {
    fn category(&self) -> ErrorCategory {
        match self {
            Self::InvalidInput(_) => ErrorCategory::Validation,
            Self::WriterReopenFailed | Self::CursorEncodeFailed => ErrorCategory::Internal,
        }
    }

    fn user_message(&self) -> Option<&'static str> {
        match self {
            Self::InvalidInput(_) => None,
            Self::WriterReopenFailed => Some("application log writer could not reopen"),
            Self::CursorEncodeFailed => Some("application log cursor could not be encoded"),
        }
    }
}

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
    ) -> Result<ApplicationLogSnapshot, ApplicationLogError> {
        validate(&request)?;
        let filter_digest = filter_digest(&request.filter);
        let mut positions = [None; 3];
        for value in &request.cursors {
            let cursor: LogCursor = decode_opaque_cursor(value).map_err(|_| {
                ApplicationLogError::InvalidInput("invalid application log cursor".into())
            })?;
            let index = usize::from(cursor.level);
            if cursor.session_id != self.runtime.session_id()
                || cursor.filter_digest != filter_digest
                || cursor.direction != direction_id(request.direction)
                || positions.get(index).is_none_or(Option::is_some)
            {
                return Err(ApplicationLogError::InvalidInput(
                    "application log cursor context changed".into(),
                ));
            }
            positions[index] = Some(cursor.sequence);
        }
        if request.direction != LogDirection::Latest && positions.contains(&None) {
            return Err(ApplicationLogError::InvalidInput(
                "each log level requires a cursor".into(),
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
            .map_err(|error| ApplicationLogError::InvalidInput(error.to_string()))?;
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
            .collect::<Result<Vec<_>, ApplicationLogError>>()?;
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
    ) -> Result<std::sync::Arc<infrastructure::logging::LogRecord>, ApplicationLogError> {
        if session_id != self.runtime.session_id() {
            return Err(ApplicationLogError::InvalidInput(
                "application log session changed".into(),
            ));
        }
        self.runtime.record(sequence).map_err(|_| {
            ApplicationLogError::InvalidInput("application log record has expired".into())
        })
    }

    pub fn reopen_writer(
        &self,
    ) -> Result<infrastructure::logging::WriterHealth, ApplicationLogError> {
        self.runtime
            .reopen_writer()
            .map_err(|_| ApplicationLogError::WriterReopenFailed)?;
        Ok(self.runtime.health())
    }

    fn cursor(
        &self,
        level: LogLevel,
        sequence: u64,
        filter_digest: &str,
        direction: LogDirection,
    ) -> Result<String, ApplicationLogError> {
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
        .map_err(|_| ApplicationLogError::CursorEncodeFailed)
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

fn validate(request: &ApplicationLogRequest) -> Result<(), ApplicationLogError> {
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
        return Err(ApplicationLogError::InvalidInput(
            "application log request exceeds its budget".into(),
        ));
    }
    Ok(())
}
