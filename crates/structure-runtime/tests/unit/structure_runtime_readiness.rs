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
