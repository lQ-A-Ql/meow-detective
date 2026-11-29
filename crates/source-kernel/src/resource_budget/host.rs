use super::MIB;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use sysinfo::System;

struct HostMemory {
    system: System,
    refreshed: Instant,
}

static MEMORY: LazyLock<Mutex<HostMemory>> = LazyLock::new(|| {
    let mut system = System::new().expect("host memory telemetry must initialize");
    system.refresh_memory();
    assert!(
        system.total_memory() > 0,
        "host memory size must be available"
    );
    Mutex::new(HostMemory {
        system,
        refreshed: Instant::now(),
    })
});

pub fn available_memory_bytes() -> u64 {
    let mut memory = MEMORY.lock().expect("host memory telemetry lock poisoned");
    if memory.refreshed.elapsed() >= Duration::from_millis(100) {
        memory.system.refresh_memory();
        memory.refreshed = Instant::now();
    }
    let reserve = (memory.system.total_memory() / 20).clamp(256 * MIB, 2 * 1024 * MIB);
    memory.system.available_memory().saturating_sub(reserve)
}

pub fn process_memory_capacity_bytes() -> u64 {
    available_memory_bytes()
        .saturating_add(crate::runtime_resources::current_rss_mb().saturating_mul(MIB))
}
