use std::collections::BTreeSet;

use domain::structure::{ActivitySubject, StructureRequest, StructureStage};

use super::{
    super::{frontier::CapabilityIndex, ActivityDag, ActivityDefinition, BindingContext},
    TargetConsumers, TargetControlError, TargetControlResult,
};

impl TargetConsumers {
    pub(in crate::structure_runtime) fn bind_derived(
        &mut self,
        parent: &domain::structure::SourceCaptureRef,
        derived: &domain::structure::SourceCaptureRef,
    ) -> TargetControlResult<()> {
        if self.explicit {
            return Ok(());
        }
        let parent = ActivitySubject::Source {
            capture: parent.clone(),
        }
        .identity()
        .map_err(|_| TargetControlError::InvalidRequest)?;
        let derived = ActivitySubject::Source {
            capture: derived.clone(),
        }
        .identity()
        .map_err(|_| TargetControlError::InvalidRequest)?;
        self.require_target(&parent)?;
        self.admit_result(&derived)?;
        self.aliases.entry(parent).or_default().insert(derived);
        Ok(())
    }

    pub(super) fn index_analysis_targets(&mut self, dag: &ActivityDag) -> TargetControlResult<()> {
        for (key, analysis) in dag.definitions().filter(|(_, definition)| {
            definition.stage == StructureStage::InvestigationAnalysis
                && definition.subject.source().is_some()
        }) {
            for (_, definition) in dag.definitions() {
                if let Some(target) = definition.subject.target() {
                    let id = target
                        .identity()
                        .map_err(|_| TargetControlError::InvalidRequest)?;
                    if self.known.contains(&id)
                        && super::super::goal_requirements::analysis_applies(analysis, target)?
                    {
                        self.required.entry(id).or_default().insert(key.clone());
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn admit_result(&mut self, target_id: &str) -> TargetControlResult<()> {
        if self.explicit {
            return self.require_target(target_id);
        }
        if self.known.len() >= 4096 && !self.known.contains(target_id) {
            return Err(TargetControlError::Capacity);
        }
        self.known.insert(target_id.into());
        Ok(())
    }

    fn admit_subject(&mut self, subject: &ActivitySubject) -> TargetControlResult<()> {
        let id = subject
            .identity()
            .map_err(|_| TargetControlError::InvalidRequest)?;
        if self.known.len() >= 4096 && !self.known.contains(&id) {
            return Err(TargetControlError::Capacity);
        }
        self.known.insert(id);
        Ok(())
    }

    pub(super) fn bind_definitions(
        &mut self,
        request: &StructureRequest,
        dag: &ActivityDag,
        keys: &BTreeSet<String>,
        capabilities: &CapabilityIndex,
        captures: &std::collections::BTreeMap<String, domain::structure::SourceCaptureRef>,
        required_inputs: &BTreeSet<String>,
    ) -> TargetControlResult<()> {
        self.observe(dag)?;
        for key in keys {
            let definition = dag
                .get(key)
                .ok_or_else(|| TargetControlError::UnknownActivity(key.clone()))?;
            if definition.subject.source().is_some_and(|capture| {
                request.source_scope.contains(capture)
                    && !required_inputs.contains(&capture.source.source_id)
            }) {
                continue;
            }
            let mut views = BTreeSet::new();
            let mut sources = BTreeSet::new();
            for id in &definition.work.input_capability_versions {
                let entry = capabilities
                    .get(id)
                    .map_err(super::super::RuntimeError::from)?
                    .ok_or(TargetControlError::InvalidRequest)?;
                views.insert(entry.capability.view_id.as_str());
                if let Some(capture) = (BindingContext {
                    request,
                    changed: entry,
                    capabilities,
                    admitted_captures: captures,
                    source_queries: None,
                })
                .source_capture_for_view(&entry.capability.view_id)?
                {
                    let subject = ActivitySubject::Source {
                        capture: capture.clone(),
                    };
                    if !self.explicit {
                        self.admit_subject(&subject)?;
                    }
                    sources.insert(
                        subject
                            .identity()
                            .map_err(|_| TargetControlError::InvalidRequest)?,
                    );
                }
            }
            if self.explicit && definition.stage == StructureStage::InvestigationAnalysis {
                self.bind_analysis(request, definition, key, capabilities, captures)?;
            } else if self.explicit && definition.subject.source().is_some() {
                self.bind_explicit(request, dag, definition, key, &views, capabilities)?;
            } else if !self.explicit {
                if let Some(target) = definition.subject.target() {
                    let id = target
                        .identity()
                        .map_err(|_| TargetControlError::InvalidRequest)?;
                    for source in sources {
                        self.aliases.entry(source).or_default().insert(id.clone());
                    }
                }
                if definition.subject.source().is_some()
                    && definition.stage != StructureStage::InvestigationAnalysis
                {
                    let unresolved = self
                        .known
                        .iter()
                        .filter(|id| !self.roots.contains_key(*id))
                        .cloned()
                        .collect::<Vec<_>>();
                    for target in unresolved {
                        self.require_discovery(dag, &target, key)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn bind_explicit(
        &mut self,
        request: &StructureRequest,
        dag: &ActivityDag,
        definition: &ActivityDefinition,
        key: &str,
        views: &BTreeSet<&str>,
        capabilities: &CapabilityIndex,
    ) -> TargetControlResult<()> {
        for target in &request.targets {
            let id = target
                .identity()
                .map_err(|_| TargetControlError::InvalidRequest)?;
            if views.contains(target.view_id()) {
                self.required.entry(id).or_default().insert(key.into());
            } else if definition.stage != StructureStage::InvestigationAnalysis
                && !capabilities
                    .entries()
                    .any(|entry| entry.capability.view_id == target.view_id())
            {
                self.require_discovery(dag, &id, key)?;
            }
        }
        Ok(())
    }

    pub(in crate::structure_runtime) fn has_analysis_target_binding(
        &self,
        key: &str,
        consumer: &str,
        definition: &ActivityDefinition,
    ) -> bool {
        // Target-subject analysis entries enter `required` only after the exact
        // namespace/source binding succeeds in `bind_analysis`.
        self.explicit
            && definition.scope_id == self.scope_id
            && definition.stage == StructureStage::InvestigationAnalysis
            && definition.subject.target().is_some()
            && self
                .required
                .get(consumer)
                .is_some_and(|keys| keys.contains(key))
    }

    fn bind_analysis(
        &mut self,
        request: &StructureRequest,
        definition: &ActivityDefinition,
        key: &str,
        capabilities: &CapabilityIndex,
        captures: &std::collections::BTreeMap<String, domain::structure::SourceCaptureRef>,
    ) -> TargetControlResult<()> {
        for target in &request.targets {
            if super::super::goal_requirements::analysis_for_target(
                request,
                definition,
                target,
                capabilities,
                captures,
            )? {
                self.required
                    .entry(
                        target
                            .identity()
                            .map_err(|_| TargetControlError::InvalidRequest)?,
                    )
                    .or_default()
                    .insert(key.into());
            }
        }
        Ok(())
    }
}
