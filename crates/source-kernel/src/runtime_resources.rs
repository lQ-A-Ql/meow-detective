mod process_counters;
pub use process_counters::{ProcessCounterSnapshot, ProcessIoCounters};

pub fn current_rss_mb() -> u64 {
    process_memory_bytes().0 / (1024 * 1024)
}

pub fn peak_rss_mb() -> u64 {
    process_memory_bytes().1 / (1024 * 1024)
}

pub fn default_memory_soft_limit_mb() -> u64 {
    default_memory_hard_limit_mb().saturating_mul(9) / 10
}

pub fn default_memory_hard_limit_mb() -> u64 {
    crate::resource_budget::process_memory_capacity_bytes() / (1024 * 1024)
}

pub fn memory_hard_limit_exceeded_for_rss(rss_mb: u64, limit_mb: u64) -> bool {
    rss_mb > 0 && rss_mb >= limit_mb
}

#[cfg(target_os = "windows")]
fn process_memory_bytes() -> (u64, u64) {
    use windows_sys::Win32::System::{
        ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
        Threading::GetCurrentProcess,
    };
    let mut counters = PROCESS_MEMORY_COUNTERS {
        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    // SAFETY: the process handle is always valid for the current process and
    // the initialized structure matches the Windows API layout and size.
    let ok = unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut counters,
            std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        )
    };
    if ok == 0 {
        (0, 0)
    } else {
        (
            counters.WorkingSetSize as u64,
            counters.PeakWorkingSetSize as u64,
        )
    }
}

#[cfg(not(target_os = "windows"))]
fn process_memory_bytes() -> (u64, u64) {
    (0, 0)
}

#[cfg(test)]
#[path = "../tests/unit/runtime_resources.rs"]
mod tests;
