use infrastructure::logging::{LogDirection, LogFilter, LogPage, WriterHealth};

pub struct ApplicationLogRequest {
    pub direction: LogDirection,
    pub cursors: Vec<String>,
    pub filter: LogFilter,
    pub limit_per_level: u32,
}

pub struct ApplicationLogPage {
    pub data: LogPage,
    pub forward_cursor: String,
    pub backward_cursor: String,
    pub file_dropped: u64,
}

pub struct ApplicationLogSnapshot {
    pub session_id: String,
    pub upper_sequence: u64,
    pub pages: Vec<ApplicationLogPage>,
    pub writer: WriterHealth,
}
