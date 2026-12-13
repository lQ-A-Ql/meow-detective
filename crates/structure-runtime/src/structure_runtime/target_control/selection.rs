use std::collections::BTreeSet;

use persistence_sqlite::repositories::structure_run_control_repo::RunControlScope;

use super::{TargetConsumers, TargetControlError, TargetControlResult};

#[cfg(test)]
#[path = "../../../tests/unit/structure_target_derived_selection.rs"]
mod tests;

impl TargetConsumers {
    pub fn resolve(
        &self,
        scope: Option<&RunControlScope>,
    ) -> TargetControlResult<BTreeSet<String>> {
        if let Some(scope) = scope {
            scope.validate().map_err(TargetControlError::from)?;
        }
        let Some(RunControlScope::Targets { target_ids }) = scope else {
            return Ok(self.known.clone());
        };
        let mut selected = BTreeSet::new();
        let mut pending = target_ids.iter().cloned().collect::<Vec<_>>();
        let mut visited = BTreeSet::new();
        while let Some(id) = pending.pop() {
            if !visited.insert(id.clone()) {
                continue;
            }
            if visited.len() > 8192 {
                return Err(TargetControlError::Capacity);
            }
            if self.known.contains(&id) {
                selected.insert(id.clone());
            }
            if let Some(aliases) = self.aliases.get(&id) {
                pending.extend(aliases.iter().cloned());
            } else if !self.known.contains(&id) {
                return Err(TargetControlError::UnknownTarget(id.clone()));
            }
        }
        Ok(selected)
    }

    pub(super) fn target_roots(&self, target: &str) -> TargetControlResult<BTreeSet<String>> {
        self.require_target(target)?;
        let mut roots = self.direct_roots(target);
        if self.aliases.contains_key(target) {
            let subjects = self.resolve(Some(&RunControlScope::Targets {
                target_ids: BTreeSet::from([target.into()]),
            }))?;
            for subject in &subjects {
                roots.extend(self.direct_roots(subject));
            }
        }
        Ok(roots)
    }

    fn direct_roots(&self, subject: &str) -> BTreeSet<String> {
        let mut roots = self.roots.get(subject).cloned().unwrap_or_default();
        if roots.is_empty() {
            roots.extend(self.discovery.get(subject).into_iter().flatten().cloned());
        }
        roots.extend(self.required.get(subject).into_iter().flatten().cloned());
        roots
    }
}
