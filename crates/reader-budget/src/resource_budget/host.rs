use std::{
    sync::{Arc, LazyLock, Mutex, Weak},
    time::{Duration, Instant},
};

use super::{ProcessResourcePolicy, ResourceProfile, MIB};

mod ledger;
pub(super) use ledger::{HostCharges, HostObservation, RecentGrant};

pub const MEMORY_SAMPLE_MAX_AGE: Duration = Duration::from_millis(500);

/// Distinct physical, system-commit and process measurements, in bytes.
#[derive(Debug, Clone, Copy)]
pub struct HostMemorySnapshot {
    pub total_physical_bytes: Option<u64>,
    pub available_physical_bytes: Option<u64>,
    pub available_commit_bytes: Option<u64>,
    pub resident_bytes: Option<u64>,
    pub private_bytes: Option<u64>,
    pub captured_at: Instant,
}

impl HostMemorySnapshot {
    pub fn valid_at(&self, now: Instant) -> bool {
        now.checked_duration_since(self.captured_at)
            .is_some_and(|age| age <= MEMORY_SAMPLE_MAX_AGE)
            && [
                self.total_physical_bytes,
                self.available_physical_bytes,
                self.available_commit_bytes,
                self.resident_bytes,
                self.private_bytes,
            ]
            .into_iter()
            .all(|n| n.is_some_and(|n| n > 0))
    }

    pub(super) fn observation(
        &self,
        policy: ProcessResourcePolicy,
        now: Instant,
    ) -> Option<HostObservation> {
        if !self.valid_at(now) {
            return None;
        }
        const UNMANAGED_GROWTH_RESERVE: u64 = 256 * MIB;
        let reserve = physical_reserve(policy.profile, self.total_physical_bytes.unwrap_or(0));
        let commit_reserve = match policy.profile {
            ResourceProfile::Standard => reserve,
            ResourceProfile::Workstation => 1024 * MIB,
        };
        let resident = self.resident_bytes?;
        let resident_target_headroom = policy
            .resident_target_bytes
            .saturating_sub(resident)
            .saturating_sub(UNMANAGED_GROWTH_RESERVE);
        let physical_headroom = self.available_physical_bytes?.saturating_sub(reserve);
        let commit_headroom = self.available_commit_bytes?.saturating_sub(commit_reserve);
        Some(HostObservation {
            at: self.captured_at,
            profile: policy.profile,
            resident_target_headroom,
            physical_headroom,
            commit_headroom,
            usage: [resident, self.private_bytes?],
        })
    }
}

fn physical_reserve(profile: ResourceProfile, total: u64) -> u64 {
    match profile {
        ResourceProfile::Standard => (total / 20).clamp(256 * MIB, 2048 * MIB),
        ResourceProfile::Workstation => 1024 * MIB,
    }
}

static MEMORY: LazyLock<Mutex<HostMemorySnapshot>> = LazyLock::new(|| Mutex::new(capture()));

pub fn host_memory_snapshot() -> HostMemorySnapshot {
    let mut memory = MEMORY.lock().unwrap_or_else(|p| p.into_inner());
    if memory.captured_at.elapsed() >= Duration::from_millis(100) {
        *memory = capture();
    }
    *memory
}

#[cfg(target_os = "windows")]
fn capture() -> HostMemorySnapshot {
    use windows_sys::Win32::System::{
        ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION},
        SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
    };
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: status is initialized with the documented structure length.
    let ok = unsafe { GlobalMemoryStatusEx(&mut status) } != 0;
    let mut performance = PERFORMANCE_INFORMATION {
        cb: std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32,
        ..Default::default()
    };
    // SAFETY: performance is writable and initialized with the exact API layout size.
    let performance_ok = unsafe {
        GetPerformanceInfo(
            &mut performance,
            std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32,
        )
    } != 0;
    let available_commit_bytes = performance_ok
        .then_some(())
        .and_then(|_| performance.CommitLimit.checked_sub(performance.CommitTotal))
        .and_then(|pages| pages.checked_mul(performance.PageSize))
        .and_then(|bytes| u64::try_from(bytes).ok());
    let process = crate::runtime_resources::process_memory_snapshot();
    HostMemorySnapshot {
        total_physical_bytes: ok.then_some(status.ullTotalPhys),
        available_physical_bytes: ok.then_some(status.ullAvailPhys),
        available_commit_bytes,
        resident_bytes: process.resident_bytes,
        private_bytes: process.private_bytes,
        captured_at: Instant::now(),
    }
}

#[cfg(not(target_os = "windows"))]
fn capture() -> HostMemorySnapshot {
    let mut system = sysinfo::System::new().ok();
    if let Some(system) = &mut system {
        system.refresh_memory();
    }
    HostMemorySnapshot {
        total_physical_bytes: system.as_ref().map(sysinfo::System::total_memory),
        available_physical_bytes: system.as_ref().map(sysinfo::System::available_memory),
        available_commit_bytes: None,
        resident_bytes: None,
        private_bytes: None,
        captured_at: Instant::now(),
    }
}

pub trait PressureReclaimer: Send + Sync {
    /// Remove idle cache index owners only; never invalidate a source/session.
    fn reclaim_idle(&self);
}
static RECLAIMERS: LazyLock<Mutex<Vec<Weak<dyn PressureReclaimer>>>> =
    LazyLock::new(Mutex::default);

pub fn register_reclaimer(reclaimer: Arc<dyn PressureReclaimer>) {
    let mut reclaimers = RECLAIMERS.lock().unwrap_or_else(|p| p.into_inner());
    reclaimers.retain(|r| r.strong_count() > 0);
    reclaimers.push(Arc::downgrade(&reclaimer));
}

pub fn reclaim_idle() {
    let reclaimers: Vec<_> = {
        let mut entries = RECLAIMERS.lock().unwrap_or_else(|p| p.into_inner());
        entries.retain(|entry| entry.strong_count() > 0);
        entries.iter().filter_map(Weak::upgrade).collect()
    };
    for reclaimer in reclaimers {
        reclaimer.reclaim_idle();
    }
    trim_working_set_if_due();
    invalidate_memory_snapshot();
}

pub(super) fn invalidate_memory_snapshot() {
    let mut memory = MEMORY.lock().unwrap_or_else(|p| p.into_inner());
    *memory = capture();
}

#[cfg(target_os = "windows")]
fn trim_working_set_if_due() {
    static LAST_TRIM: Mutex<Option<Instant>> = Mutex::new(None);
    const MIN_TRIM_INTERVAL: Duration = Duration::from_secs(2);
    {
        let mut last = LAST_TRIM.lock().unwrap_or_else(|p| p.into_inner());
        let now = Instant::now();
        if last.is_some_and(|at| now.saturating_duration_since(at) < MIN_TRIM_INTERVAL) {
            return;
        }
        *last = Some(now);
    }
    use windows_sys::Win32::System::{
        ProcessStatus::K32EmptyWorkingSet, Threading::GetCurrentProcess,
    };
    // SAFETY: GetCurrentProcess returns the current-process pseudo-handle, and
    // K32EmptyWorkingSet only trims resident working-set pages without releasing
    // or invalidating any live allocations.
    let _ = unsafe { K32EmptyWorkingSet(GetCurrentProcess()) };
}

#[cfg(not(target_os = "windows"))]
fn trim_working_set_if_due() {}

#[cfg(test)]
#[path = "../../tests/unit/host_memory.rs"]
mod tests;
