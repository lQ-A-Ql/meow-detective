use std::{sync::LazyLock, time::Duration};

use crate::{resource_budget::global_pool, source_runtime::leaf_schedule::SchedulerLimits};

use super::{LeafAdmission, LeafAdmissionLimits};

pub fn global_leaf_admission() -> &'static LeafAdmission {
    static ADMISSION: LazyLock<LeafAdmission> = LazyLock::new(|| {
        LeafAdmission::new(
            global_pool().clone(),
            LeafAdmissionLimits {
                scheduler: SchedulerLimits {
                    max_domains: 256,
                    max_work_items: 4096,
                    max_consumers: 8192,
                    max_poll_steps: 256,
                },
                max_waiters: 8192,
                known_domain_inflight: 8192,
                wait_interval: Duration::from_millis(10),
            },
        )
        .expect("global leaf admission limits are valid")
    });
    &ADMISSION
}
