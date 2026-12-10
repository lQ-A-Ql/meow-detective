use std::{
    cell::OnceCell,
    collections::{BTreeMap, BTreeSet},
};

use domain::structure::{
    canonical_identity, SourceRevisionRef, TargetResult, TargetSelector, TargetStatus,
};
use persistence_sqlite::repositories::structure_activity_repo::ActivityRecord;

use super::super::{
    target_control::DemandPlan, ActivityDag, ActivityDefinition, RuntimeError, RuntimeReport,
};
use super::request_identity::RequestIdentity;

pub(super) struct ReportIdentity<'a> {
    request: &'a RequestIdentity<'a>,
    subjects: BTreeMap<&'a str, ReportSubject<'a>>,
    activities: Vec<ReportActivity<'a>>,
    consumers: BTreeMap<String, Vec<usize>>,
    results: BTreeMap<&'a str, &'a TargetResult>,
    incomplete: BTreeSet<&'a str>,
}

struct ReportSubject<'a> {
    identity: String,
    definition: &'a ActivityDefinition,
    parameter_source: OnceCell<Result<Option<SourceRevisionRef>, serde_json::Error>>,
}

pub(super) struct ReportActivity<'a> {
    pub record: &'a ActivityRecord,
    pub definition: &'a ActivityDefinition,
}

impl<'a> ReportIdentity<'a> {
    pub fn new(
        request: &'a RequestIdentity<'a>,
        dag: &'a ActivityDag,
        plan: &DemandPlan,
        report: &'a RuntimeReport,
        consumers: &BTreeSet<String>,
    ) -> Result<Self, RuntimeError> {
        let mut subjects = BTreeMap::new();
        for (key, definition) in dag.definitions() {
            subjects.insert(
                key.as_str(),
                ReportSubject {
                    identity: definition
                        .subject
                        .identity()
                        .map_err(|_| RuntimeError::InvalidDefinition)?,
                    definition,
                    parameter_source: OnceCell::new(),
                },
            );
        }
        let mut results = BTreeMap::new();
        let mut incomplete = BTreeSet::new();
        for target in &report.target_results {
            results.entry(target.target_id.as_str()).or_insert(target);
            if target.status != TargetStatus::Verified {
                incomplete.insert(target.target_id.as_str());
            }
        }
        let mut identities = Self {
            request,
            subjects,
            activities: Vec::with_capacity(report.activities.len()),
            consumers: BTreeMap::new(),
            results,
            incomplete,
        };
        if request.has_completion_goals() {
            identities.index_activities(dag, plan, report, consumers)?;
        }
        Ok(identities)
    }

    fn index_activities(
        &mut self,
        dag: &'a ActivityDag,
        plan: &DemandPlan,
        report: &'a RuntimeReport,
        consumers: &BTreeSet<String>,
    ) -> Result<(), RuntimeError> {
        for activity in &report.activities {
            let definition = dag
                .get(&activity.work_key)
                .ok_or(RuntimeError::InvalidOutput)?;
            let mut selected = plan
                .work_consumers
                .get(&activity.work_key)
                .cloned()
                .unwrap_or_default();
            selected.insert(self.subject(&activity.work_key)?.to_owned());
            if let Some(native) = report.native_results.get(&activity.work_key) {
                selected.insert(canonical_identity(
                    "source-capture-v1",
                    native.source_capture(),
                )?);
            } else if !self.request.has_targets() || definition.subject.target().is_none() {
                let mut analysis = BTreeSet::new();
                for consumer in consumers.difference(&selected) {
                    if !plan.cancelled_targets.contains(consumer)
                        && self.analysis_consumer(&activity.work_key, consumer)?
                    {
                        analysis.insert(consumer.clone());
                    }
                }
                selected.extend(analysis);
            }
            for consumer in selected.intersection(consumers) {
                if !plan.cancelled_targets.contains(consumer) {
                    self.consumers
                        .entry(consumer.clone())
                        .or_default()
                        .push(self.activities.len());
                }
            }
            self.activities.push(ReportActivity {
                record: activity,
                definition,
            });
        }
        Ok(())
    }

    pub fn target(&self, consumer: &str) -> Option<&'a TargetSelector> {
        self.request.target(consumer)
    }

    pub fn subject(&self, work_key: &str) -> Result<&str, RuntimeError> {
        self.subjects
            .get(work_key)
            .map(|subject| subject.identity.as_str())
            .ok_or(RuntimeError::InvalidOutput)
    }

    pub fn activities(&self, consumer: &str) -> impl Iterator<Item = &ReportActivity<'a>> {
        self.consumers
            .get(consumer)
            .into_iter()
            .flatten()
            .map(|&index| &self.activities[index])
    }

    pub fn result(&self, consumer: &str) -> Option<&'a TargetResult> {
        self.results.get(consumer).copied()
    }

    pub fn incomplete(&self, consumer: &str) -> bool {
        self.incomplete.contains(consumer)
    }

    pub fn analysis_consumer(&self, work_key: &str, consumer: &str) -> Result<bool, RuntimeError> {
        let subject = self
            .subjects
            .get(work_key)
            .ok_or(RuntimeError::InvalidOutput)?;
        if let Some(target) = self.target(consumer) {
            return super::consumers::analysis_applies(subject.definition, target);
        }
        if subject.identity == consumer {
            return Ok(true);
        }
        if self.request.has_targets() {
            return Ok(false);
        }
        let source = match subject.definition.subject.source() {
            Some(capture) => Some(&capture.source),
            None => self.parameter_source(work_key)?,
        };
        Ok(source.is_some_and(|source| self.request.source(consumer) == Some(source)))
    }

    pub fn parameter_source(
        &self,
        work_key: &str,
    ) -> Result<Option<&SourceRevisionRef>, RuntimeError> {
        let subject = self
            .subjects
            .get(work_key)
            .ok_or(RuntimeError::InvalidOutput)?;
        subject
            .parameter_source
            .get_or_init(|| {
                subject
                    .definition
                    .parameters
                    .get("source")
                    .cloned()
                    .map(serde_json::from_value)
                    .transpose()
            })
            .as_ref()
            .map(Option::as_ref)
            .map_err(|_| RuntimeError::InvalidDefinition)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/structure_goal_report_identity.rs"]
mod tests;
