mod pressure;
mod process_counters;
pub use pressure::{start_resource_pressure_monitor, ResourcePressureMonitor};
pub use process_counters::{ProcessCounterSnapshot, ProcessIoCounters};

/// Process working set and private allocation counters are different measurements.
#[derive(Debug, Clone, Copy, Default)]
pub struct ProcessMemorySnapshot {
    pub resident_bytes: Option<u64>,
    pub peak_resident_bytes: Option<u64>,
    pub private_bytes: Option<u64>,
}

pub fn current_rss_mb() -> u64 {
    process_memory_snapshot().resident_bytes.unwrap_or(0) / (1024 * 1024)
}

pub fn peak_rss_mb() -> u64 {
    process_memory_snapshot().peak_resident_bytes.unwrap_or(0) / (1024 * 1024)
}

pub fn default_memory_soft_limit_mb() -> u64 {
    default_memory_hard_limit_mb().saturating_mul(9) / 10
}

pub fn default_memory_hard_limit_mb() -> u64 {
    crate::resource_budget::process_resource_policy().resident_target_bytes / (1024 * 1024)
}

pub fn memory_hard_limit_exceeded_for_rss(rss_mb: u64, limit_mb: u64) -> bool {
    rss_mb > 0 && rss_mb >= limit_mb
}

#[cfg(target_os = "windows")]
pub fn process_memory_snapshot() -> ProcessMemorySnapshot {
    use windows_sys::Win32::System::{
        ProcessStatus::{
            GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
        },
        Threading::GetCurrentProcess,
    };
    let mut counters = PROCESS_MEMORY_COUNTERS_EX {
        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    // SAFETY: the current-process handle is valid and counters has the initialized
    // extended layout and matching byte length required by GetProcessMemoryInfo.
    let ok = unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            (&mut counters as *mut PROCESS_MEMORY_COUNTERS_EX).cast::<PROCESS_MEMORY_COUNTERS>(),
            std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        )
    };
    if ok == 0 {
        return ProcessMemorySnapshot::default();
    }
    ProcessMemorySnapshot {
        resident_bytes: Some(counters.WorkingSetSize as u64),
        peak_resident_bytes: Some(counters.PeakWorkingSetSize as u64),
        private_bytes: Some(counters.PrivateUsage as u64),
    }
}

#[cfg(not(target_os = "windows"))]
pub fn process_memory_snapshot() -> ProcessMemorySnapshot {
    ProcessMemorySnapshot::default()
}

#[cfg(test)]
#[path = "../tests/unit/runtime_resources.rs"]
mod tests;
