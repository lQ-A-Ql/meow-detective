use std::collections::{BTreeMap, BTreeSet};

use domain::structure::{
    AcquisitionId, ActivityState, ActivitySubject, CapabilityKind, OrderingRequirement,
    SourceCaptureRef, SourceRevisionRef, StructureStage, WorkIdentity,
};

use super::Readiness;
use crate::structure_runtime::{ActivityDag, ActivityDefinition};

fn definition(name: &str, dependencies: BTreeSet<String>) -> ActivityDefinition {
    let subject = ActivitySubject::Source {
        capture: SourceCaptureRef::new(
            SourceRevisionRef {
                case_id: "case".into(),
                source_id: "source".into(),
                revision: 1,
            },
            AcquisitionId::new("acquisition").unwrap(),
        )
        .unwrap(),
    };
    ActivityDefinition {
        work: WorkIdentity {
            adapter_id: "reader".into(),
            adapter_version: "1".into(),
            operation_id: name.into(),
            goal_id: "inventory".into(),
            input_capability_versions: BTreeSet::from(["input".into()]),
            selector_sha256: subject.selector_digest().unwrap(),
            version_witness_sha256: "a".repeat(64),
            scope_witness_sha256: "b".repeat(64),
            ordering: OrderingRequirement::Unordered,
            policy_version: "1".into(),
        },
        subject,
        stage: StructureStage::ReadVerification,
        scope_id: "scope".into(),
        required_capabilities: BTreeSet::from([CapabilityKind::BlockRange]),
        requested_coverage: None,
        dependencies,
        parameters: serde_json::Value::Null,
    }
}

#[test]
fn terminal_successors_release_subscriptions_to_a_running_parent_across_windows() {
    let parent = definition("parent", BTreeSet::new());
    let parent_key = parent.key().unwrap();
    let mut dag = ActivityDag::new(3, 4).unwrap();
    dag.insert_batch(vec![parent]).unwrap();
    let states = BTreeMap::from([(parent_key.clone(), ActivityState::Running)]);
    let mut readiness = Readiness::default();
    for ordinal in 0..128 {
        let child = definition(
            &format!("child-{ordinal}"),
            BTreeSet::from([parent_key.clone()]),
        );
        let child_key = child.key().unwrap();
        let leaf = definition(
            &format!("leaf-{ordinal}"),
            BTreeSet::from([child_key.clone()]),
        );
        let leaf_key = leaf.key().unwrap();
        let keys = dag.insert_batch(vec![child, leaf]).unwrap();
        let mut states = states.clone();
        states.extend(keys.iter().map(|key| (key.clone(), ActivityState::Pending)));
        readiness.register(&keys, &dag, &states).unwrap();
        assert!(readiness.pop_ready().is_none());
        readiness.completed(&child_key, ActivityState::Cancelled);
        assert_eq!(readiness.pop_blocked(), Some(leaf_key.clone()));
        readiness.completed(&leaf_key, ActivityState::Blocked);
        dag.retire_completed(&keys).unwrap();
        assert!(readiness.dependents.is_empty());
        assert!(readiness.outstanding.is_empty());
    }
    readiness.completed(&parent_key, ActivityState::Succeeded);
    assert!(readiness.pop_ready().is_none());
    assert!(readiness.pop_blocked().is_none());
}
#[test]
fn dispatch_deferral_preserves_first_queue_time_and_releases_tracking() {
    use super::DispatchDeferral;
    use std::time::{Duration, Instant};

    let mut readiness = Readiness::default();
    let key = "queued".to_owned();
    let first = Instant::now() - Duration::from_millis(10);
    readiness.begin_dispatch_wait(&key, first);
    readiness.defer_ready(key.clone());
    assert_eq!(readiness.pop_ready(), Some(key.clone()));
    readiness.note_dispatch_deferral(&key, DispatchDeferral::Publication);
    readiness.note_dispatch_deferral(&key, DispatchDeferral::Resources);
    readiness.begin_dispatch_wait(&key, Instant::now());
    readiness.defer_ready(key.clone());
    let wait = &readiness.dispatch_wait[&key];
    assert_eq!(wait.queued_at, first);
    assert!(wait.publication && wait.resources && !wait.backoff);
    assert_eq!(readiness.pop_ready(), Some(key.clone()));
    readiness.finish_dispatch_wait(&key, "operation");
    assert!(readiness.dispatch_wait.is_empty());

    readiness.begin_dispatch_wait(&key, first);
    readiness.defer_ready(key.clone());
    readiness.completed(&key, ActivityState::Cancelled);
    assert!(readiness.dispatch_wait.is_empty());
}

#[test]
fn admission_retry_count_tracks_attempts_through_exhaustion() {
    let mut readiness = Readiness::default();
    let key = "busy-activity";
    assert_eq!(readiness.admission_retry_count(key), 0);
    for expected in 1..=8 {
        assert!(readiness.back_off_admission(key));
        assert_eq!(readiness.admission_retry_count(key), expected);
    }
    assert!(!readiness.back_off_admission(key));
    assert_eq!(readiness.admission_retry_count(key), 8);
}

#[test]
fn backoff_exhausted_logs_structured_fields_and_returns_io_unavailable() {
    let events = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let subscriber = ReadinessWarnCapture(events.clone());
    let error = tracing::subscriber::with_default(subscriber, || {
        crate::structure_runtime::coordinator_work::log_backoff_exhausted("work-1", 8, "execution")
    });
    assert!(matches!(
        error,
        crate::structure_runtime::RuntimeError::Target(
            domain::structure::TargetFailure::IoUnavailable
        )
    ));
    let recorded = events.lock().unwrap();
    assert_eq!(recorded.len(), 1);
    assert!(recorded[0].contains("work_key=work-1"));
    assert!(recorded[0].contains("attempts=8"));
    assert!(recorded[0].contains("stage=\"execution\""));
    assert!(recorded[0].contains("reason=\"admission_backoff_exhausted\""));
}

struct ReadinessWarnCapture(std::sync::Arc<std::sync::Mutex<Vec<String>>>);

impl tracing::Subscriber for ReadinessWarnCapture {
    fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
        *metadata.level() <= tracing::Level::WARN
    }

    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        struct Formatter(String);
        impl tracing::field::Visit for Formatter {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                self.0.push_str(&format!("{}={value:?} ", field.name()));
            }
        }
        let mut visitor = Formatter(String::new());
        event.record(&mut visitor);
        self.0.lock().unwrap().push(visitor.0);
    }

    fn enter(&self, _: &tracing::span::Id) {}

    fn exit(&self, _: &tracing::span::Id) {}
}

impl super::Readiness {
    pub(crate) fn register(
        &mut self,
        keys: &std::collections::BTreeSet<String>,
        dag: &crate::structure_runtime::ActivityDag,
        states: &std::collections::BTreeMap<String, domain::structure::ActivityState>,
    ) -> Result<(), crate::structure_runtime::RuntimeError> {
        self.register_with_completed(keys, dag, states, &std::collections::BTreeMap::new())
    }
}
