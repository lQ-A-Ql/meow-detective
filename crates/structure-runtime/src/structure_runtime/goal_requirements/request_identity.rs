use std::collections::BTreeMap;

use domain::structure::{
    canonical_identity, SourceRevisionRef, StructureGoal, StructureRequest, TargetSelector,
};

use super::super::RuntimeError;

pub(in crate::structure_runtime) struct RequestIdentity<'a> {
    targets: BTreeMap<String, &'a TargetSelector>,
    sources: BTreeMap<String, &'a SourceRevisionRef>,
    completion_goals: bool,
}

impl<'a> RequestIdentity<'a> {
    pub(in crate::structure_runtime) fn new(
        request: &'a StructureRequest,
    ) -> Result<Self, RuntimeError> {
        let mut targets = BTreeMap::new();
        for target in &request.targets {
            let identity = target
                .identity()
                .map_err(|_| RuntimeError::InvalidDefinition)?;
            targets.entry(identity).or_insert(target);
        }
        let sources = request
            .source_scope
            .iter()
            .map(|capture| {
                Ok((
                    canonical_identity("source-capture-v1", capture)?,
                    &capture.source,
                ))
            })
            .collect::<Result<_, RuntimeError>>()?;
        Ok(Self {
            targets,
            sources,
            completion_goals: request
                .goals
                .iter()
                .any(|goal| *goal != StructureGoal::Analyze),
        })
    }

    pub(super) fn target(&self, consumer: &str) -> Option<&'a TargetSelector> {
        self.targets.get(consumer).copied()
    }

    pub(super) fn has_targets(&self) -> bool {
        !self.targets.is_empty()
    }

    pub(super) fn source(&self, consumer: &str) -> Option<&'a SourceRevisionRef> {
        self.sources.get(consumer).copied()
    }

    pub(super) fn has_completion_goals(&self) -> bool {
        self.completion_goals
    }
}
