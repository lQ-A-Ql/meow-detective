use super::*;

impl ActivityDag {
    pub(crate) fn insert_batch(
        &mut self,
        activities: Vec<ActivityDefinition>,
    ) -> Result<BTreeSet<String>, RuntimeError> {
        self.insert_with_completed(activities, &BTreeSet::new())
    }
}
