use domain::structure::{TargetFailure, TargetStatus};

use super::{coordinator::Coordinator, BindingContext, BindingDecision, RuntimeError};

impl Coordinator<'_> {
    pub(super) fn discover(&mut self, id: &str) -> Result<(), RuntimeError> {
        let changed = self
            .capabilities
            .get(id)?
            .ok_or(RuntimeError::InvalidOutput)?
            .clone();
        let mut operations = self
            .start
            .registry
            .matching(&changed)
            .into_iter()
            .map(|handler| {
                let descriptor = handler.descriptor();
                (
                    (
                        descriptor.adapter_id,
                        descriptor.operation_id,
                        id.to_owned(),
                    ),
                    None,
                )
            })
            .collect::<std::collections::BTreeMap<_, _>>();
        for candidate in self.pending.on_publish(&changed)? {
            let (adapter, operation, anchor, _) = self
                .waiting
                .get(&candidate)
                .ok_or(RuntimeError::InvalidDefinition)?
                .clone();
            operations.insert((adapter, operation, anchor), Some(candidate));
        }
        for ((adapter, operation, anchor), pending_id) in operations {
            if !self.start.request.adapter_hints.is_empty()
                && !self.start.request.adapter_hints.contains(&adapter)
            {
                continue;
            }
            let handler = self
                .start
                .registry
                .get(&adapter, &operation)
                .ok_or(RuntimeError::MissingOperation)?;
            let anchor_entry = self
                .capabilities
                .get(&anchor)?
                .ok_or(RuntimeError::InvalidDefinition)?;
            let decision = handler.bind(&BindingContext {
                request: self.start.request,
                changed: anchor_entry,
                capabilities: &self.capabilities,
                admitted_captures: &self.authorized_captures,
            });
            let decision = match decision {
                Ok(decision) => decision,
                Err(RuntimeError::Target(failure)) => {
                    self.binding_failure(&anchor, pending_id.as_deref(), failure)?
                }
                Err(error) => return Err(error),
            };
            self.apply_binding(decision, adapter, operation, anchor, pending_id)?;
        }
        Ok(())
    }

    fn binding_failure(
        &mut self,
        anchor: &str,
        pending_id: Option<&str>,
        failure: TargetFailure,
    ) -> Result<BindingDecision, RuntimeError> {
        let Some(id) = pending_id else {
            let entry = self
                .capabilities
                .get(anchor)?
                .ok_or(RuntimeError::InvalidDefinition)?;
            self.target_control
                .binding_failures
                .insert(anchor.into(), failure.clone());
            let results = self
                .start
                .request
                .targets
                .iter()
                .filter(|target| target.view_id() == entry.capability.view_id)
                .map(|target| {
                    super::target_control::failure::target_result(target, failure.clone())
                })
                .collect::<Result<Vec<_>, _>>()?;
            return Ok(BindingDecision::Rejected(results));
        };
        let (_, _, _, target_id) = self
            .waiting
            .get(id)
            .ok_or(RuntimeError::InvalidDefinition)?;
        let mut result = self
            .results
            .get(target_id)
            .ok_or(RuntimeError::InvalidOutput)?
            .clone();
        result.status = super::goal_requirements::failure_status(&failure);
        result.evidence_ids.clear();
        result.error = Some(failure);
        Ok(BindingDecision::Rejected(vec![result]))
    }

    fn apply_binding(
        &mut self,
        decision: BindingDecision,
        adapter: String,
        operation: String,
        anchor: String,
        pending_id: Option<String>,
    ) -> Result<(), RuntimeError> {
        if let Some(id) = &pending_id {
            self.pending.remove(id)?;
            self.waiting.remove(id);
        }
        match decision {
            BindingDecision::NotMatched => {}
            BindingDecision::Rejected(results) => {
                for result in results {
                    result.validate().map_err(|_| RuntimeError::InvalidOutput)?;
                    if result.status == TargetStatus::Verified {
                        return Err(RuntimeError::InvalidOutput);
                    }
                    if !self.accept_control_result(&result.target_id, &anchor)? {
                        continue;
                    }
                    self.results.insert(result.target_id.clone(), result);
                }
            }
            BindingDecision::Bound(definitions) => self.insert(definitions)?,
            BindingDecision::RequiresEvidence {
                candidate_id,
                prerequisites,
                result,
            } => {
                let result = *result;
                result.validate().map_err(|_| RuntimeError::InvalidOutput)?;
                if result.status != TargetStatus::NeedsEvidence {
                    return Err(RuntimeError::InvalidOutput);
                }
                let waiting = (adapter, operation, anchor.clone(), result.target_id.clone());
                if self
                    .waiting
                    .get(&candidate_id)
                    .is_some_and(|existing| existing != &waiting)
                {
                    return Err(RuntimeError::ConflictingWork);
                }
                self.pending.register(candidate_id.clone(), prerequisites)?;
                if !self.accept_control_result(&result.target_id, &anchor)? {
                    self.pending.remove(&candidate_id)?;
                    return Ok(());
                }
                self.waiting.insert(candidate_id, waiting);
                self.results.insert(result.target_id.clone(), result);
            }
        }
        Ok(())
    }
}
