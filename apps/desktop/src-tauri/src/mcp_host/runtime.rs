use super::settings::{load_settings, persist_settings};
use super::{handler::router, McpHostError};
use crate::state::AppState;
use domain::mcp::{HostMetrics, HostPolicy, HostStatus};
use std::{
    net::SocketAddr,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
};
use tokio::{net::TcpListener, sync::Semaphore, task::JoinHandle};
use tokio_util::sync::CancellationToken;

struct RunningServer {
    address: SocketAddr,
    cancel: CancellationToken,
    task: JoinHandle<()>,
}

pub struct McpHostRuntime {
    pub(super) admission: Arc<super::admission::Admission>,
    pub(super) execution_cancel: Mutex<CancellationToken>,
    settings_path: PathBuf,
    settings: Mutex<HostPolicy>,
    running: Mutex<Option<RunningServer>>,
    last_error: Mutex<Option<String>>,
    operation: tokio::sync::Mutex<()>,
    live: Arc<AtomicBool>,
    pub(super) requests: Arc<Semaphore>,
    pub(super) audit_requests: Arc<Semaphore>,
    pub(super) audit_waiters: Arc<Semaphore>,
    active_requests: AtomicU64,
    total_calls: AtomicU64,
    successful_calls: AtomicU64,
    failed_calls: AtomicU64,
    cancelled_calls: AtomicU64,
    total_duration_ms: AtomicU64,
}

impl McpHostRuntime {
    pub(crate) fn new(settings_path: PathBuf) -> Self {
        Self {
            settings_path,
            admission: Arc::new(Default::default()),
            execution_cancel: Mutex::new(CancellationToken::new()),
            settings: Mutex::new(HostPolicy::default()),
            running: Mutex::new(None),
            last_error: Mutex::new(None),
            operation: tokio::sync::Mutex::new(()),
            live: Arc::new(AtomicBool::new(false)),
            requests: Arc::new(Semaphore::new(2)),
            audit_requests: Arc::new(Semaphore::new(2)),
            audit_waiters: Arc::new(Semaphore::new(16)),
            active_requests: AtomicU64::new(0),
            total_calls: AtomicU64::new(0),
            successful_calls: AtomicU64::new(0),
            failed_calls: AtomicU64::new(0),
            cancelled_calls: AtomicU64::new(0),
            total_duration_ms: AtomicU64::new(0),
        }
    }

    pub fn begin_request(&self) {
        self.active_requests.fetch_add(1, Ordering::AcqRel);
    }

    pub fn finish_request(&self, success: bool, cancelled: bool, duration_ms: u64) {
        self.active_requests.fetch_sub(1, Ordering::AcqRel);
        self.total_calls.fetch_add(1, Ordering::AcqRel);
        self.total_duration_ms
            .fetch_add(duration_ms, Ordering::AcqRel);
        if success {
            self.successful_calls.fetch_add(1, Ordering::AcqRel);
        } else {
            self.failed_calls.fetch_add(1, Ordering::AcqRel);
        }
        if cancelled {
            self.cancelled_calls.fetch_add(1, Ordering::AcqRel);
        }
    }

    pub fn metrics(&self) -> HostMetrics {
        let total_calls = self.total_calls.load(Ordering::Acquire);
        let total_duration_ms = self.total_duration_ms.load(Ordering::Acquire);
        HostMetrics {
            running: self.live.load(Ordering::Acquire),
            active_requests: self.active_requests.load(Ordering::Acquire) as u32,
            queued_requests: self.admission.pending_total(),
            total_calls,
            successful_calls: self.successful_calls.load(Ordering::Acquire),
            failed_calls: self.failed_calls.load(Ordering::Acquire),
            cancelled_calls: self.cancelled_calls.load(Ordering::Acquire),
            total_duration: std::time::Duration::from_millis(total_duration_ms),
            current_rss_mb: app_services::tasks::current_rss_mb(),
            peak_rss_mb: app_services::tasks::peak_rss_mb(),
        }
    }

    pub fn status(&self) -> Result<HostStatus, McpHostError> {
        let running = self.running.lock().map_err(|_| McpHostError::State)?;
        Ok(HostStatus {
            policy: self
                .settings
                .lock()
                .map_err(|_| McpHostError::State)?
                .clone(),
            listener: running
                .as_ref()
                .filter(|_| self.live.load(Ordering::Acquire))
                .map(|server| server.address),
            last_error: self
                .last_error
                .lock()
                .map_err(|_| McpHostError::State)?
                .clone(),
        })
    }

    pub fn tool_enabled(&self, name: &str) -> Result<bool, McpHostError> {
        let settings = self.settings.lock().map_err(|_| McpHostError::State)?;
        Ok(settings.allows(name))
    }

    pub async fn initialize(&self, state: AppState) {
        let _operation = self.operation.lock().await;
        let path = self.settings_path.clone();
        let settings = tokio::task::spawn_blocking(move || load_settings(&path))
            .await
            .map_err(|_| McpHostError::State)
            .and_then(|result| result);
        match settings {
            Ok(settings) => {
                if let Err(error) = mcp_adapter::validate_settings(&settings) {
                    self.fail_closed();
                    self.record_error(error.to_string());
                    return;
                }
                if let Ok(mut guard) = self.settings.lock() {
                    *guard = settings.clone();
                }
                if settings.enabled {
                    if let Err(error) = self
                        .start_on(state, SocketAddr::from(([127, 0, 0, 1], 3001)))
                        .await
                    {
                        self.record_error(error.to_string());
                    }
                }
            }
            Err(error) => {
                self.fail_closed();
                self.record_error(error.to_string());
            }
        }
    }

    pub async fn configure(
        self: &Arc<Self>,
        state: AppState,
        settings: HostPolicy,
    ) -> Result<HostStatus, McpHostError> {
        // A cancelled IPC waiter must not interrupt the transition between
        // writing the policy and activating or stopping the listener.
        let host = self.clone();
        tokio::spawn(async move { host.apply_settings(state, settings).await })
            .await
            .map_err(|_| McpHostError::State)?
    }

    async fn apply_settings(
        &self,
        state: AppState,
        settings: HostPolicy,
    ) -> Result<HostStatus, McpHostError> {
        let _operation = self.operation.lock().await;
        mcp_adapter::validate_settings(&settings)?;
        let was_running = self.live.load(Ordering::Acquire);
        if settings.enabled && !was_running {
            if let Err(error) = self
                .start_on(state.clone(), SocketAddr::from(([127, 0, 0, 1], 3001)))
                .await
            {
                self.record_error(error.to_string());
                return Err(error);
            }
        }
        let path = self.settings_path.clone();
        let policy = settings.clone();
        let persisted = tokio::task::spawn_blocking(move || persist_settings(&path, &policy))
            .await
            .map_err(|_| McpHostError::State)
            .and_then(|result| result);
        if let Err(error) = persisted {
            if !was_running {
                self.stop().await;
            }
            self.record_error(error.to_string());
            return Err(error);
        }
        *self.settings.lock().map_err(|_| McpHostError::State)? = settings.clone();
        if !settings.enabled {
            self.stop().await;
        }
        self.record_error_clear();
        self.status()
    }

    pub(super) async fn start_on(
        &self,
        state: AppState,
        address: SocketAddr,
    ) -> Result<(), McpHostError> {
        if self.live.load(Ordering::Acquire) {
            return Ok(());
        }
        let listener = TcpListener::bind(address)
            .await
            .map_err(McpHostError::Bind)?;
        let address = listener.local_addr()?;
        let cancel = CancellationToken::new();
        *self
            .execution_cancel
            .lock()
            .map_err(|_| McpHostError::State)? = CancellationToken::new();
        let app = router(state, cancel.clone());
        let shutdown = cancel.clone();
        let live = self.live.clone();
        live.store(true, Ordering::Release);
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app)
                .with_graceful_shutdown(shutdown.cancelled_owned())
                .await;
            live.store(false, Ordering::Release);
        });
        *self.running.lock().map_err(|_| McpHostError::State)? = Some(RunningServer {
            address,
            cancel,
            task,
        });
        Ok(())
    }

    pub fn shutdown(&self) {
        self.cancel_execution();
        self.live.store(false, Ordering::Release);
        self.abort_task();
    }

    async fn stop(&self) {
        self.cancel_execution();
        self.live.store(false, Ordering::Release);
        if let Some(task) = self.abort_task() {
            let _ = task.await;
        }
    }

    fn abort_task(&self) -> Option<JoinHandle<()>> {
        if let Ok(mut guard) = self.running.lock() {
            if let Some(server) = guard.take() {
                server.cancel.cancel();
                server.task.abort();
                return Some(server.task);
            }
        }
        None
    }

    fn cancel_execution(&self) {
        if let Ok(cancel) = self.execution_cancel.lock() {
            cancel.cancel();
        }
    }

    fn record_error(&self, error: String) {
        if let Ok(mut guard) = self.last_error.lock() {
            *guard = Some(error);
        }
    }

    fn fail_closed(&self) {
        self.shutdown();
        if let Ok(mut settings) = self.settings.lock() {
            settings.enabled = false;
        }
    }

    fn record_error_clear(&self) {
        if let Ok(mut guard) = self.last_error.lock() {
            *guard = None;
        }
    }
}
