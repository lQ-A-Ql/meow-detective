use std::{
    io,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex,
    },
    thread::JoinHandle,
    time::Duration,
};

use crate::resource_budget::global_pool;

static MONITOR_RUNNING: AtomicBool = AtomicBool::new(false);

/// Runtime-owned pressure loop. Drop requests stop, wakes the loop and joins it.
pub struct ResourcePressureMonitor {
    stop: Arc<(Mutex<bool>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}

pub fn start_resource_pressure_monitor() -> io::Result<ResourcePressureMonitor> {
    MONITOR_RUNNING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .map_err(|_| {
            io::Error::new(
                io::ErrorKind::AlreadyExists,
                "resource pressure monitor already running",
            )
        })?;
    let stop = Arc::new((Mutex::new(false), Condvar::new()));
    let thread_stop = stop.clone();
    let pool = global_pool().clone();
    let thread = std::thread::Builder::new()
        .name("resource-pressure".into())
        .spawn(move || {
            let mut previous = None;
            let mut valid_previous = None;
            loop {
                let sample = crate::resource_budget::host_memory_snapshot();
                let valid = sample.valid_at(std::time::Instant::now());
                if valid_previous != Some(valid) {
                    if valid {
                        tracing::info!("resource memory telemetry available");
                    } else {
                        tracing::warn!(
                            "resource memory telemetry degraded; positive byte growth paused"
                        );
                    }
                    valid_previous = Some(valid);
                }
                let capacity = pool.limits();
                if previous != Some(capacity) {
                    pool.changes().notify();
                    previous = Some(capacity);
                }
                let requested = pool.take_reclaim_request();
                if requested || !valid || pool.available().bytes == 0 {
                    crate::resource_budget::reclaim_idle();
                }
                let stopped = thread_stop.0.lock().unwrap_or_else(|p| p.into_inner());
                let stopped = thread_stop
                    .1
                    .wait_timeout_while(stopped, Duration::from_millis(100), |stop| !*stop)
                    .unwrap_or_else(|p| p.into_inner())
                    .0;
                if *stopped {
                    break;
                }
            }
        });
    match thread {
        Ok(thread) => Ok(ResourcePressureMonitor {
            stop,
            thread: Some(thread),
        }),
        Err(error) => {
            MONITOR_RUNNING.store(false, Ordering::Release);
            Err(error)
        }
    }
}

impl Drop for ResourcePressureMonitor {
    fn drop(&mut self) {
        *self.stop.0.lock().unwrap_or_else(|p| p.into_inner()) = true;
        self.stop.1.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        MONITOR_RUNNING.store(false, Ordering::Release);
    }
}
