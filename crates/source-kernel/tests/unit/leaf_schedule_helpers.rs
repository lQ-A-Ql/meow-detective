use super::*;
use crate::source_runtime::leaf_schedule::ClassSnapshot;

impl LeafScheduler {
    pub(crate) fn domain_snapshot(&self, domain: &HostIoDomainId) -> Option<[ClassSnapshot; 3]> {
        self.domains.get(domain).map(DomainQueue::snapshot)
    }

    pub(crate) fn work_count(&self) -> usize {
        self.items.len()
    }

    pub(crate) fn consumer_count(&self) -> usize {
        self.consumers
    }
}
