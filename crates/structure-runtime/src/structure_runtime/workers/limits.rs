use domain::structure::StructureRequest;
use source_kernel::resources as resource_budget;

use super::RuntimeError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkerPoolLimits {
    workers: usize,
    capacity: usize,
    input_proofs: usize,
}

impl WorkerPoolLimits {
    pub fn for_request(
        request: &StructureRequest,
        activity_count: usize,
    ) -> Result<Self, RuntimeError> {
        let policy = &request.resource_policy;
        policy
            .validate()
            .map_err(|_| RuntimeError::InvalidDefinition)?;
        if activity_count == 0 {
            return Err(RuntimeError::Capacity);
        }
        let global = resource_budget::global_pool().limits();
        let capacity = (policy.active_work_items as usize).min(activity_count);
        let workers = [
            policy.cpu as u64,
            policy.readers as u64,
            policy.handles as u64,
            global.cpu,
            global.readers,
            global.handles,
            global.workers,
            capacity as u64,
        ]
        .into_iter()
        .min()
        .expect("worker bounds contain the request policy") as usize;
        if workers == 0 {
            return Err(RuntimeError::Capacity);
        }
        Ok(Self {
            workers,
            capacity,
            input_proofs: policy.active_work_items as usize + 1,
        })
    }

    pub fn workers(self) -> usize {
        self.workers
    }

    pub fn capacity(self) -> usize {
        self.capacity
    }

    pub fn input_proofs(self) -> usize {
        self.input_proofs
    }
}
