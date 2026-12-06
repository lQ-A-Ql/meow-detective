use super::context::CaseContext;
use crate::state::AppState;
use persistence_sqlite::read_operation::{ReadCancellation, ReadStopReason};
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;
use transport::CommandError;

pub(super) struct Invocation {
    pub request_id: String,
    pub case_id: String,
    pub session_id: String,
    pub actor: String,
    pub http: bool,
    pub cancel: CancellationToken,
    pub reads: Arc<ReadCancellation>,
    file_session: Mutex<Option<PendingFileSession>>,
    monitor: tokio::task::JoinHandle<()>,
}

struct PendingFileSession {
    evidence: app_services::evidence::EvidenceService,
    case_id: domain::CaseId,
    handle_id: String,
    published: bool,
}

impl Drop for PendingFileSession {
    fn drop(&mut self) {
        if !self.published {
            let _ = self.evidence.close(&self.case_id, &self.handle_id);
        }
    }
}

pub(super) struct SqlInterruption(tokio::task::JoinHandle<()>);

impl Drop for SqlInterruption {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Invocation {
    pub(super) fn new(
        state: &AppState,
        case: Option<CaseContext>,
        request_cancel: CancellationToken,
        content: bool,
    ) -> Result<Self, CommandError> {
        let (case_id, session_id) = {
            let active = state
                .active_case
                .lock()
                .map_err(|_| CommandError::internal("案件状态不可用"))?;
            let active = active.as_ref().ok_or_else(CommandError::no_active_case)?;
            (active.meta.id.0.clone(), active.session_id.clone())
        };
        if case
            .as_ref()
            .is_some_and(|case| case.case_id != case_id || case.session_id != session_id)
        {
            return Err(CommandError::conflict("案件上下文已失效"));
        }
        let http = case.is_some();
        let actor = if http { "http" } else { "desktop" }.into();
        let shutdown = state
            .mcp_host
            .execution_cancel
            .lock()
            .map_err(|_| CommandError::internal("MCP 状态不可用"))?
            .clone();
        let cancel = request_cancel.child_token();
        let reads = Arc::new(ReadCancellation::default());
        let monitor_reads = reads.clone();
        let monitor_cancel = cancel.clone();
        let monitor = tokio::spawn(async move {
            let deadline = tokio::time::sleep(std::time::Duration::from_secs(if content {
                60
            } else {
                30
            }));
            tokio::select! {
                _ = monitor_cancel.cancelled() => { monitor_reads.cancel(); },
                _ = shutdown.cancelled() => { monitor_reads.cancel(); monitor_cancel.cancel(); },
                _ = deadline => { monitor_reads.time_out(); monitor_cancel.cancel(); },
            }
        });
        Ok(Self {
            request_id: uuid::Uuid::new_v4().to_string(),
            case_id,
            session_id,
            actor,
            http,
            cancel,
            reads,
            file_session: Mutex::new(None),
            monitor,
        })
    }

    pub fn check(&self) -> Result<(), CommandError> {
        if self.cancel.is_cancelled() {
            self.reads.cancel();
        }
        match self.reads.reason() {
            Some(ReadStopReason::TimedOut) => {
                return Err(CommandError::timeout("MCP 请求超过执行时间"))
            }
            Some(ReadStopReason::Cancelled) => {
                return Err(CommandError::cancelled("MCP 请求已取消"))
            }
            None => {}
        }
        Ok(())
    }

    pub(super) fn track_file_session(
        &self,
        evidence: app_services::evidence::EvidenceService,
        case_id: domain::CaseId,
        handle_id: String,
    ) -> Result<(), CommandError> {
        let pending = PendingFileSession {
            evidence,
            case_id,
            handle_id,
            published: false,
        };
        let mut session = self
            .file_session
            .lock()
            .map_err(|_| CommandError::internal("MCP 会话状态不可用"))?;
        if session.is_some() {
            return Err(CommandError::internal("MCP 请求已拥有待读取会话"));
        }
        *session = Some(pending);
        Ok(())
    }

    pub(super) fn publish_file_session(&self) -> Result<(), CommandError> {
        self.check()?;
        let pending = self
            .file_session
            .lock()
            .map_err(|_| CommandError::internal("MCP 会话状态不可用"))?
            .take();
        if let Some(mut session) = pending {
            session.published = true;
        }
        Ok(())
    }

    pub fn interrupt_sql(&self, connection: &mut rusqlite::Connection) -> SqlInterruption {
        let progress_cancel = self.cancel.clone();
        let _ = connection.progress_handler(1000, Some(move || progress_cancel.is_cancelled()));
        let interrupt = connection.get_interrupt_handle();
        let cancel = self.cancel.clone();
        SqlInterruption(tokio::spawn(async move {
            cancel.cancelled().await;
            interrupt.interrupt();
        }))
    }
}

impl Drop for Invocation {
    fn drop(&mut self) {
        self.reads.cancel();
        self.cancel.cancel();
        self.monitor.abort();
    }
}
