use std::io::{Read, Seek};
use std::path::PathBuf;

mod admission;
mod boxed;
mod factory;
mod metrics;
mod native_observation;
mod native_trace;
pub use metrics::EvidenceReadMetrics;
pub use native_observation::NativeReadLog;
pub use native_trace::{
    NativeReadTraceFactory, NativeReadTraceFailure, NativeReadTraceSession, NativeReadTraceSink,
};
mod fixed_vhd;
pub use admission::{ReaderAdmission, ReaderAllocationScope, ReaderResourceHold};
mod partition_window;

pub use factory::{EvidenceReaderFactory, ReaderCapabilities, SharedReaderFactory};
pub use fixed_vhd::{fixed_vhd_payload_length, open_fixed_vhd_payload};
pub use partition_window::PartitionWindowReader;

/// Upper bound on the number of bytes read when inspecting file headers or magic values.
pub const MAGIC_HEADER_LIMIT: usize = 8 * 1024;

#[derive(Debug, Clone)]
pub struct ReaderInfo {
    pub path: PathBuf,
    pub size: u64,
    pub kind: String,
}

pub trait EvidenceReader: Read + Seek + Send {
    fn info(&self) -> &ReaderInfo;
    fn bind_operation_trace(
        &mut self,
        _sink: std::sync::Arc<dyn NativeReadTraceSink>,
    ) -> std::io::Result<bool> {
        Ok(false)
    }
    fn read_with_control(
        &mut self,
        output: &mut [u8],
        cancel: &std::sync::atomic::AtomicBool,
        deadline_unix_ms: Option<u64>,
    ) -> std::io::Result<usize> {
        check_read_control(cancel, deadline_unix_ms)?;
        let length = self.read(output)?;
        if let Err(error) = check_read_control(cancel, deadline_unix_ms) {
            output[..length].fill(0);
            return Err(error);
        }
        Ok(length)
    }
    fn validate_read_scope(&self) -> std::io::Result<()> {
        Ok(())
    }

    fn read_metrics(&self) -> EvidenceReadMetrics {
        EvidenceReadMetrics::default()
    }

    /// Sequential scan callers own buffering and do not consume speculative bytes.
    fn configure_content_scan(&mut self) {}

    /// Forces subsequent reads to consume the current backing instead of a cache.
    fn configure_fresh_read(&mut self) {}

    /// Preferred physical read size for callers that maintain an aligned
    /// metadata cache. Zero means that the reader has no explicit preference.
    fn preferred_read_granularity(&self) -> usize {
        0
    }
    fn reserve_work(
        &self,
        _bytes: u64,
    ) -> std::io::Result<Option<std::sync::Arc<dyn ReaderResourceHold>>> {
        Ok(None)
    }
}

pub fn check_read_control(
    cancel: &std::sync::atomic::AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> std::io::Result<()> {
    if cancel.load(std::sync::atomic::Ordering::Acquire) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::Interrupted,
            "evidence read cancelled",
        ));
    }
    if let Some(deadline) = deadline_unix_ms {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(std::io::Error::other)?
            .as_millis();
        if now >= u128::from(deadline) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "evidence read deadline expired",
            ));
        }
    }
    Ok(())
}
