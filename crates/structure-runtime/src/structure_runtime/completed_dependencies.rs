use std::collections::BTreeSet;

use domain::structure::ActivityState;
use persistence_sqlite::repositories::StructureRunRepo;

use super::{coordinator::Coordinator, ActivityDefinition, RuntimeError};

impl Coordinator<'_> {
    pub(super) fn completed_dependencies(
        &mut self,
        definitions: &[ActivityDefinition],
    ) -> Result<BTreeSet<String>, RuntimeError> {
        let incoming = definitions
            .iter()
            .map(|definition| definition.work.key())
            .collect::<Result<BTreeSet<_>, _>>()?;
        let required = definitions
            .iter()
            .flat_map(|definition| definition.dependencies.iter())
            .filter(|key| self.dag.get(key).is_none() && !incoming.contains(*key))
            .cloned()
            .collect::<BTreeSet<_>>();
        let repository = StructureRunRepo::new(&*self.start.connection);
        for key in &required {
            let stored = repository
                .get_activity(&self.start.owner.key, &self.start.owner.attempt_id, key)?
                .ok_or(RuntimeError::MissingDependency)?;
            let activity = stored.registration.activity;
            if !activity.state.is_terminal() {
                return Err(RuntimeError::MissingDependency);
            }
            self.target_control
                .window
                .completed_dependencies
                .insert(key.clone(), activity.state);
            if activity.state == ActivityState::Succeeded
                && repository
                    .activity_unavailability(
                        &self.start.owner.key,
                        &self.start.owner.attempt_id,
                        key,
                    )?
                    .is_some()
            {
                self.target_control
                    .window
                    .unavailable_dependencies
                    .insert(key.clone());
            }
        }
        Ok(required)
    }
}
