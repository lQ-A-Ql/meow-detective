use super::{ResourceError, ResourceKind, ResourcePermit, ResourcePool, Resources};

/// Nonblocking admission for a retained allocation that grows in steps.
/// Keep the charge after its data in the owner's field/drop order.
#[derive(Default)]
pub struct MemoryCharge {
    used: usize,
    admitted: usize,
    holds: Vec<ResourcePermit>,
}

impl MemoryCharge {
    pub fn used(&self) -> usize {
        self.used
    }

    pub fn grow(&mut self, pool: &ResourcePool, bytes: usize) -> Result<(), ResourceError> {
        // Round only the grant, not the accounting. A small pool can still
        // admit the exact request without an artificial minimum.
        const STEP: usize = 64 * 1024;
        let needed = self.used.saturating_add(bytes);
        let limit = pool.static_limits().bytes;
        if needed as u64 > limit {
            return Err(ResourceError::Limit {
                resource: ResourceKind::Bytes,
                required: needed as u64,
                limit,
            });
        }
        if needed > self.admitted {
            let delta = needed - self.admitted;
            let preferred = delta.max(STEP).min(
                usize::try_from(limit.saturating_sub(self.admitted as u64)).unwrap_or(usize::MAX),
            );
            let acquire = |bytes| {
                pool.try_acquire(
                    Resources {
                        bytes: bytes as u64,
                        ..Resources::default()
                    },
                    None,
                )
            };
            match acquire(preferred) {
                Ok(hold) => {
                    self.holds.push(hold);
                    self.admitted += preferred;
                }
                Err(ResourceError::Busy | ResourceError::Limit { .. }) if preferred != delta => {
                    self.holds.push(acquire(delta)?);
                    self.admitted += delta;
                }
                Err(error) => return Err(error),
            }
        }
        self.used = needed;
        Ok(())
    }
}
