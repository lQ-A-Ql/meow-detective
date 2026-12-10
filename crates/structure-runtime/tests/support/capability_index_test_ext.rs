use crate::structure_runtime::frontier::{
    CapabilityEntry, CapabilityIndex, Frontier, FrontierError,
};

pub trait CapabilityIndexTestExt {
    fn publish(&mut self, entry: CapabilityEntry) -> Result<bool, FrontierError>;

    fn publish_to_frontier(
        &mut self,
        entry: CapabilityEntry,
        frontier: &mut Frontier,
    ) -> Result<bool, FrontierError>;

    fn publish_batch_to_frontier(
        &mut self,
        entries: Vec<CapabilityEntry>,
        frontier: &mut Frontier,
    ) -> Result<Vec<String>, FrontierError>;
}

impl CapabilityIndexTestExt for CapabilityIndex {
    fn publish(&mut self, entry: CapabilityEntry) -> Result<bool, FrontierError> {
        let mut frontier = Frontier::new(1)?;
        Ok(!self
            .prepare_batch(&[entry], &mut frontier)?
            .publish()
            .is_empty())
    }

    fn publish_to_frontier(
        &mut self,
        entry: CapabilityEntry,
        frontier: &mut Frontier,
    ) -> Result<bool, FrontierError> {
        Ok(!self.prepare_batch(&[entry], frontier)?.publish().is_empty())
    }

    fn publish_batch_to_frontier(
        &mut self,
        entries: Vec<CapabilityEntry>,
        frontier: &mut Frontier,
    ) -> Result<Vec<String>, FrontierError> {
        Ok(self.prepare_batch(&entries, frontier)?.publish())
    }
}
