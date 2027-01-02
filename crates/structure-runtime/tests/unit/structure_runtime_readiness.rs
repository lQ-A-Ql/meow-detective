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
            selector_blake3: subject.selector_digest().unwrap(),
            version_witness_blake3: "a".repeat(64),
            scope_witness_digest: "b".repeat(64),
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
fn admission_wait_retries_on_release_or_host_refresh_instead_of_exhausting() {
    let mut readiness = Readiness::default();
    let key = "busy-activity";
    for version in 0..15 {
        readiness.defer_admission(key, "execution", version);
        let wait = &readiness.admission_waits[key];
        assert!(readiness.waiting_on_admission_at(
            key,
            version + 1,
            wait.retry_after - std::time::Duration::from_millis(1)
        ));
        assert!(readiness.waiting_on_admission_at(key, version, wait.retry_after));
        assert!(!readiness.waiting_on_admission_at(key, version + 1, wait.retry_after));
        assert!(!readiness.waiting_on_admission_at(key, version, wait.refresh_at));
    }
    let timeout = import_core::pipeline::IMPORT_ADMISSION_TIMEOUT;
    readiness.admission_waits.get_mut(key).unwrap().since -= timeout;
    readiness.defer_admission(key, "execution", 15);
    assert!(readiness.admission_expired(key));
    readiness.defer_admission(key, "preparation", 16);
    assert!(!readiness.admission_expired(key));
    readiness.completed(key, ActivityState::Cancelled);
    assert!(!readiness.waiting_on_admission(key, 14));
}

#[test]
fn admission_wait_clears_on_dispatch_and_refreshes_on_forward_progress() {
    let mut readiness = Readiness::default();
    let timeout = import_core::pipeline::IMPORT_ADMISSION_TIMEOUT;
    readiness.defer_admission("a", "execution", 1);
    readiness.admission_waits.get_mut("a").unwrap().since -= timeout;
    assert!(readiness.admission_expired("a"));
    readiness.record_progress();
    assert!(!readiness.admission_expired("a"));
    readiness.admission_waits.get_mut("a").unwrap().since -= timeout;
    assert!(readiness.admission_expired("a"));
    readiness.finish_dispatch_wait("a", "op");
    assert!(!readiness.admission_expired("a"));
    assert!(!readiness.admission_waits.contains_key("a"));
    readiness.defer_admission("b", "preparation", 2);
    readiness.clear_admission_wait("b");
    assert!(!readiness.admission_waits.contains_key("b"));
}

#[test]
fn publication_wait_survives_record_progress_and_clears_on_dispatch_or_completion() {
    let mut readiness = Readiness::default();
    let timeout = import_core::pipeline::IMPORT_ADMISSION_TIMEOUT;
    readiness.note_publication_wait("pub-a");
    *readiness.publication_waits.get_mut("pub-a").unwrap() -= timeout;
    assert!(readiness.publication_wait_expired("pub-a"));
    readiness.record_progress();
    assert!(readiness.publication_wait_expired("pub-a"));
    readiness.finish_dispatch_wait("pub-a", "op");
    assert!(!readiness.publication_wait_expired("pub-a"));

    readiness.note_publication_wait("pub-b");
    *readiness.publication_waits.get_mut("pub-b").unwrap() -= timeout;
    readiness.completed("pub-b", ActivityState::Cancelled);
    assert!(!readiness.publication_wait_expired("pub-b"));

    readiness.note_publication_wait("pub-c");
    readiness.clear_publication_wait("pub-c");
    assert!(!readiness.publication_waits.contains_key("pub-c"));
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
