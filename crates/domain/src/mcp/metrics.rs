use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostMetrics {
    pub running: bool,
    pub active_requests: u32,
    pub queued_requests: u32,
    pub total_calls: u64,
    pub successful_calls: u64,
    pub failed_calls: u64,
    pub cancelled_calls: u64,
    pub total_duration: Duration,
    pub current_rss_mb: u64,
    pub peak_rss_mb: u64,
}
