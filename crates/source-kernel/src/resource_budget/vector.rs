use super::{ResourceError, ResourceKind};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Resources {
    pub bytes: u64,
    pub readers: u64,
    pub handles: u64,
    pub workers: u64,
    pub cpu: u64,
    pub metadata: u64,
    pub catalogs: u64,
    pub io_domains: u64,
}

impl Resources {
    pub fn limit_violation(self, limit: Self) -> Option<ResourceError> {
        [
            (ResourceKind::Bytes, self.bytes, limit.bytes),
            (ResourceKind::Metadata, self.metadata, limit.metadata),
            (ResourceKind::Readers, self.readers, limit.readers),
            (ResourceKind::Handles, self.handles, limit.handles),
            (ResourceKind::Workers, self.workers, limit.workers),
            (ResourceKind::Cpu, self.cpu, limit.cpu),
            (ResourceKind::Catalogs, self.catalogs, limit.catalogs),
            (ResourceKind::IoDomains, self.io_domains, limit.io_domains),
        ]
        .into_iter()
        .find_map(|(resource, required, limit)| {
            (required > limit).then_some(ResourceError::Limit {
                resource,
                required,
                limit,
            })
        })
    }

    pub(super) fn fits(self, limit: Self) -> bool {
        self.limit_violation(limit).is_none()
    }

    pub(super) fn fits_growth(self, granted: Self, limit: Self) -> bool {
        self.fits(limit.maximum(granted))
    }

    pub(super) fn plus(self, rhs: Self) -> Self {
        Self {
            bytes: self.bytes.saturating_add(rhs.bytes),
            readers: self.readers.saturating_add(rhs.readers),
            handles: self.handles.saturating_add(rhs.handles),
            workers: self.workers.saturating_add(rhs.workers),
            cpu: self.cpu.saturating_add(rhs.cpu),
            metadata: self.metadata.saturating_add(rhs.metadata),
            catalogs: self.catalogs.saturating_add(rhs.catalogs),
            io_domains: self.io_domains.saturating_add(rhs.io_domains),
        }
    }

    pub(super) fn minus(self, rhs: Self) -> Self {
        Self {
            bytes: self.bytes - rhs.bytes,
            readers: self.readers - rhs.readers,
            handles: self.handles - rhs.handles,
            workers: self.workers - rhs.workers,
            cpu: self.cpu - rhs.cpu,
            metadata: self.metadata - rhs.metadata,
            catalogs: self.catalogs - rhs.catalogs,
            io_domains: self.io_domains - rhs.io_domains,
        }
    }

    pub(super) fn maximum(self, rhs: Self) -> Self {
        Self {
            bytes: self.bytes.max(rhs.bytes),
            readers: self.readers.max(rhs.readers),
            handles: self.handles.max(rhs.handles),
            workers: self.workers.max(rhs.workers),
            cpu: self.cpu.max(rhs.cpu),
            metadata: self.metadata.max(rhs.metadata),
            catalogs: self.catalogs.max(rhs.catalogs),
            io_domains: self.io_domains.max(rhs.io_domains),
        }
    }

    pub(super) fn minimum(self, rhs: Self) -> Self {
        Self {
            bytes: self.bytes.min(rhs.bytes),
            readers: self.readers.min(rhs.readers),
            handles: self.handles.min(rhs.handles),
            workers: self.workers.min(rhs.workers),
            cpu: self.cpu.min(rhs.cpu),
            metadata: self.metadata.min(rhs.metadata),
            catalogs: self.catalogs.min(rhs.catalogs),
            io_domains: self.io_domains.min(rhs.io_domains),
        }
    }

    pub(super) fn saturating_minus(self, rhs: Self) -> Self {
        Self {
            bytes: self.bytes.saturating_sub(rhs.bytes),
            readers: self.readers.saturating_sub(rhs.readers),
            handles: self.handles.saturating_sub(rhs.handles),
            workers: self.workers.saturating_sub(rhs.workers),
            cpu: self.cpu.saturating_sub(rhs.cpu),
            metadata: self.metadata.saturating_sub(rhs.metadata),
            catalogs: self.catalogs.saturating_sub(rhs.catalogs),
            io_domains: self.io_domains.saturating_sub(rhs.io_domains),
        }
    }
}
