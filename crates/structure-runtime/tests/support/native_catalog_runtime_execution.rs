use super::runtime_api as structure_runtime;
use persistence_sqlite::CaseReadAccess as _;
use std::collections::{BTreeMap, BTreeSet};

use domain::structure::{ActivityState, RunOwner, StructureAttemptRef, StructureRequest};
use persistence_sqlite::repositories::ActivityRecord;
use persistence_sqlite::repositories::RunActivityRegistration;
use persistence_sqlite::repositories::RunActivityUpdate;
use persistence_sqlite::repositories::StructureRunRepo;
use structure_runtime::structure_runtime::ActivityConsumers;
use structure_runtime::structure_runtime::ActivityDefinition;
use structure_runtime::structure_runtime::ActivityOutput;
use structure_runtime::structure_runtime::ExecutableRegistry;
use structure_runtime::structure_runtime::ExecutionContext;
use structure_runtime::structure_runtime::RunResources;
use structure_runtime::structure_runtime::RuntimeError;

use super::catalog_fixture::Fixture;

impl Fixture {
    pub fn admit(&self, owner: &RunOwner, activity: &ActivityDefinition) {
        let key = activity.key().unwrap();
        let repository = StructureRunRepo::new(&self.connection);
        repository
            .register_activities(
                owner,
                &[RunActivityRegistration {
                    activity: ActivityRecord {
                        case_id: self.case_id.0.clone(),
                        run_id: owner.activity_run_id().unwrap(),
                        work_key: key.clone(),
                        attempt_id: owner.attempt_id.clone(),
                        owner_id: owner.owner_id.clone(),
                        definition_sha256: activity.definition_digest().unwrap(),
                        input_capability_ids: activity.work.input_capability_versions.clone(),
                        target_id: activity.subject.identity().unwrap(),
                        state: ActivityState::Pending,
                        output_receipt: None,
                        failure: None,
                    },
                    definition: serde_json::to_value(activity).unwrap(),
                    dependencies: BTreeSet::new(),
                }],
            )
            .unwrap();
        for (expected, next) in [
            (ActivityState::Pending, ActivityState::Ready),
            (ActivityState::Ready, ActivityState::Admitted),
            (ActivityState::Admitted, ActivityState::Running),
        ] {
            repository
                .transition_activity(
                    owner,
                    RunActivityUpdate {
                        work_key: &key,
                        expected,
                        next,
                        receipt: None,
                        failure: None,
                    },
                )
                .unwrap();
        }
    }

    pub fn execute(
        &self,
        registry: &ExecutableRegistry,
        request: &StructureRequest,
        owner: &RunOwner,
        activity: &ActivityDefinition,
    ) -> Result<ActivityOutput, RuntimeError> {
        let connection =
            persistence_sqlite::CaseReadSession::open(&self.root.path().join("app.db")).unwrap();
        let batch =
            source_kernel::source_runtime::VerificationBatch::new(Some(StructureAttemptRef {
                attempt_id: owner.attempt_id.clone(),
                owner: owner.owner_id.clone(),
            }))
            .unwrap();
        let input_proofs = BTreeMap::new();
        let resources = RunResources::new(&request.resource_policy)?;
        let _resource_scope = resources.enter();
        let consumers = ActivityConsumers::direct(activity)?;
        registry
            .get(&activity.work.adapter_id, &activity.work.operation_id)
            .unwrap()
            .execute(
                activity,
                &ExecutionContext {
                    connection: connection.read(),
                    case_root: self.root.path(),
                    request,
                    owner,
                    batch: &batch,
                    input_proofs: &input_proofs,
                    cancel: &self.cancel,
                    resources: &resources,
                    consumers: &consumers,
                },
            )
    }
}
