use std::{
    collections::BTreeMap,
    io,
    sync::{atomic::AtomicBool, Mutex},
};

use domain::structure::{
    canonical_identity_digest, NativeReadPlanExpansion, NativeReadPlanRef, NativeReadService,
    NativeReadTraceAttempt, NativeReadTraceBinding, NativeReadTraceSuccess, ReadDemand,
    ReadOperationPlan,
};
use evidence_access::structure_access::{acquire_registered_scope, TargetAccessPlan};
use evidence_core::reader::{NativeReadTraceFailure, NativeReadTraceSink};

#[derive(Debug, Clone)]
pub struct Failure {
    pub bytes_read: u64,
    pub kind: io::ErrorKind,
    pub service: Option<NativeReadService>,
}

#[derive(Debug, Clone)]
pub struct Event {
    pub attempt: NativeReadTraceAttempt,
    pub result: Result<NativeReadTraceSuccess, Failure>,
}

pub struct Observer {
    pub binding: NativeReadTraceBinding,
    pub plans: Mutex<BTreeMap<String, ReadOperationPlan>>,
    pub events: Mutex<Vec<Event>>,
}

impl Observer {
    pub fn new(fixture: &super::support::Fixture, access: &TargetAccessPlan) -> Self {
        let scope = acquire_registered_scope(
            &fixture.conn,
            fixture.root.path(),
            &access.demand().source_revision,
        )
        .unwrap();
        let demand = access.demand();
        let selected = access.operation_plan().unwrap();
        let binding = NativeReadTraceBinding {
            source_revision: scope.source().clone(),
            dependency_revisions: scope.dependencies().to_vec(),
            scope_fingerprint: scope.fingerprint().into(),
            generation_identity: scope.generation_identity().into(),
            target_fingerprint: demand.target_fingerprint.clone(),
            ranges: demand.ranges.clone(),
            attempt: demand.attempt.clone().unwrap(),
            selected_plan: NativeReadPlanRef::from_plan(selected).unwrap(),
        };
        binding.validate().unwrap();
        Self {
            binding,
            plans: Mutex::new(BTreeMap::new()),
            events: Mutex::new(vec![]),
        }
    }

    pub fn events(&self) -> Vec<Event> {
        self.events.lock().unwrap().clone()
    }
}

impl NativeReadTraceSink for Observer {
    fn binding(&self) -> &NativeReadTraceBinding {
        &self.binding
    }

    fn plan(&self, sha256: &str, plan: &ReadOperationPlan) -> io::Result<()> {
        plan.validate().unwrap();
        assert_eq!(
            sha256,
            canonical_identity_digest("native-executed-read-plan-v1", plan).unwrap()
        );
        assert_eq!(sha256, self.binding.selected_plan.sha256);
        assert_eq!(
            plan.root_operation_id,
            self.binding.selected_plan.root_operation_id
        );
        let mut plans = self.plans.lock().unwrap();
        assert!(plans.len() < 16);
        plans.insert(sha256.into(), plan.clone());
        Ok(())
    }

    fn expanded_plan(
        &self,
        _expansion: &NativeReadPlanExpansion,
        _sha256: &str,
        _plan: &ReadOperationPlan,
    ) -> io::Result<()> {
        panic!("physical RAW/E01 selected plans have no native mapping expansion")
    }

    fn complete(
        &self,
        attempt: NativeReadTraceAttempt,
        outcome: Result<NativeReadTraceSuccess, NativeReadTraceFailure<'_>>,
    ) -> io::Result<()> {
        attempt.validate().unwrap();
        let result = match outcome {
            Ok(success) => {
                success.validate(&attempt).unwrap();
                Ok(success)
            }
            Err(failure) => Err(Failure {
                bytes_read: failure.bytes_read,
                kind: failure.error.kind(),
                service: failure.service.cloned(),
            }),
        };
        let mut events = self.events.lock().unwrap();
        assert!(events.len() < 4096);
        events.push(Event { attempt, result });
        Ok(())
    }
}

pub fn access(
    fixture: &super::support::Fixture,
    demand: ReadDemand,
    selected: &ReadOperationPlan,
    cancel: &AtomicBool,
) -> TargetAccessPlan {
    evidence_access::structure_access::plan_registered_access_with_plan(
        &fixture.conn,
        fixture.root.path(),
        evidence_access::structure_access::RegisteredAccessRequest {
            demand,
            file_id: None,
        },
        selected,
        cancel,
    )
    .unwrap()
}
