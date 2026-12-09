use crate as structure_runtime;
use std::collections::BTreeSet;

use domain::structure::{
    canonical_identity, canonical_identity_digest, ActivitySubject, ByteCoverage, ByteRange,
    ByteRangeSet, CapabilityKind, OrderingRequirement, ReadDemand, ReadIntent, ReadVerification,
    RunOwner, SourceCaptureRef, StructureRequest, StructureStage, TargetCoverage, TargetSelector,
    WorkIdentity,
};
use evidence_access::structure_access::{verify_registered_access, RegisteredAccessRequest};
use source_kernel::source_runtime::verification::{ValidatedReceipt, VerificationBatch};
use structure_runtime::structure_runtime::{
    source_scope_id,
    target_control::{DemandPlan, PersistedTargetControl, TargetConsumers},
    ActivityDag, ActivityDefinition,
};

use super::{fixture::Fixture, runs};

pub struct Targets {
    pub fixture: Fixture,
    pub capture: SourceCaptureRef,
    pub independent: SourceCaptureRef,
    pub request: StructureRequest,
    pub dag: ActivityDag,
    pub consumers: TargetConsumers,
    pub target_keys: Vec<String>,
    pub target_ids: Vec<String>,
    pub bytes: Vec<u8>,
}

impl Targets {
    pub fn new() -> Self {
        let fixture = Fixture::new();
        let bytes = (0..4096)
            .map(|index| (index % 251) as u8)
            .collect::<Vec<_>>();
        let capture = fixture.source("shared-control", &bytes);
        let independent = fixture.source("independent-control", b"independent target bytes");
        let mut request = fixture.request(vec![capture.clone(), independent.clone()]);
        let view = canonical_identity("registered-source-view-v1", &capture).unwrap();
        request.targets = vec![
            TargetSelector::Block {
                view_id: view.clone(),
                range: ByteRange::new(0, 2048).unwrap(),
            },
            TargetSelector::Block {
                view_id: view,
                range: ByteRange::new(2048, 2048).unwrap(),
            },
            TargetSelector::Block {
                view_id: canonical_identity("registered-source-view-v1", &independent).unwrap(),
                range: ByteRange::new(0, 24).unwrap(),
            },
        ];
        request.validate().unwrap();
        let shared = activity(
            &request,
            ActivitySubject::Source {
                capture: capture.clone(),
            },
            BTreeSet::new(),
        );
        let independent_activity = activity(
            &request,
            ActivitySubject::Source {
                capture: independent.clone(),
            },
            BTreeSet::new(),
        );
        let shared_key = shared.key().unwrap();
        let independent_key = independent_activity.key().unwrap();
        let mut definitions = vec![shared, independent_activity];
        let mut target_keys = Vec::new();
        let mut target_ids = Vec::new();
        for (index, target) in request.targets.iter().enumerate() {
            let source = if index == 2 {
                &independent_key
            } else {
                &shared_key
            };
            let definition = activity(
                &request,
                ActivitySubject::Target {
                    selector: target.clone(),
                },
                BTreeSet::from([source.clone()]),
            );
            target_ids.push(target.identity().unwrap());
            target_keys.push(definition.key().unwrap());
            definitions.push(definition);
        }
        let mut dag = ActivityDag::new(64, 256).unwrap();
        dag.insert_batch(definitions).unwrap();
        let mut consumers = TargetConsumers::new(&request).unwrap();
        consumers.observe(&dag).unwrap();
        Self {
            fixture,
            capture,
            independent,
            request,
            dag,
            consumers,
            target_keys,
            target_ids,
            bytes,
        }
    }

    pub fn running(&self, name: &str) -> RunOwner {
        let mut registration = runs::registration(&self.request, name, "attempt", "owner");
        registration.job_id = Some(
            persistence_sqlite::repositories::job_repo::JobRepo::new(&self.fixture.connection)
                .create(&self.fixture.case_id.0, name)
                .unwrap()
                .0,
        );
        let runs = persistence_sqlite::repositories::structure_run_repo::StructureRunRepo::new(
            &self.fixture.connection,
        );
        let owner = runs.create(&registration).unwrap().run.registration.owner;
        runs.transition(
            &owner,
            domain::structure::RunState::Queued,
            domain::structure::RunState::Running,
        )
        .unwrap();
        owner
    }

    pub fn plan(&self, owner: &RunOwner) -> DemandPlan {
        PersistedTargetControl::load(&self.fixture.connection, owner)
            .unwrap()
            .demand(&self.request, &self.dag, &self.consumers)
            .unwrap()
    }

    pub fn verify(
        &self,
        batch: &VerificationBatch,
        capture: &SourceCaptureRef,
        range: ByteRange,
        consumers: Vec<String>,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> std::sync::Arc<ValidatedReceipt> {
        verify_registered_access(
            &self.fixture.connection,
            self.fixture.root.path(),
            RegisteredAccessRequest {
                demand: ReadDemand::new(
                    capture.source.clone(),
                    format!(
                        "source-revision:{}:{}",
                        capture.source.source_id, capture.source.revision
                    ),
                    ReadIntent::ContentRead,
                    ByteRangeSet::new(if capture == &self.capture { 4096 } else { 24 }, [range])
                        .unwrap(),
                    self.request.resource_policy.priority,
                    None,
                    true,
                    consumers,
                    ReadVerification::ContentDigest,
                )
                .unwrap(),
                file_id: None,
            },
            batch,
            "registered-source/2",
            None,
            false,
            cancel,
        )
        .unwrap()
    }

    pub fn finish_without_source(
        &self,
        capture: &SourceCaptureRef,
        name: &str,
    ) -> (
        RunOwner,
        structure_runtime::structure_runtime::RuntimeReport,
    ) {
        use persistence_sqlite::repositories::{
            datasource_repo::DataSourceRepo, structure_run_repo::StructureRunRepo,
        };
        use structure_runtime::structure_runtime::{
            registered_registry, registered_source_seed, run, RuntimeStart,
        };
        let path = DataSourceRepo::new(&self.fixture.connection)
            .source_path(&domain::DataSourceId(capture.source.source_id.clone()))
            .unwrap();
        std::fs::remove_file(path).unwrap();
        let owner = self.running(name);
        let seeds = self
            .request
            .source_scope
            .iter()
            .map(|capture| {
                registered_source_seed(
                    &self.fixture.connection,
                    capture,
                    &source_scope_id(&self.request).unwrap(),
                )
                .unwrap()
            })
            .collect();
        let report = run(
            RuntimeStart {
                connection: &self.fixture.connection,
                case_root: self.fixture.root.path(),
                request: &self.request,
                submission: &domain::structure::StructureSubmission::from_registered(&self.request)
                    .unwrap(),
                registry: &registered_registry().unwrap(),
                owner: &owner,
                cancel: &std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            },
            seeds,
            vec![],
        )
        .unwrap();
        let runs = StructureRunRepo::new(&self.fixture.connection);
        for target in &report.target_results {
            runs.record_target(&owner, target).unwrap();
        }
        runs.record_goal_results(&owner, &report.goal_completion_metadata().unwrap())
            .unwrap();
        runs.transition(
            &owner,
            domain::structure::RunState::Running,
            domain::structure::RunState::Partial,
        )
        .unwrap();
        (owner, report)
    }
}

fn activity(
    request: &StructureRequest,
    subject: ActivitySubject,
    dependencies: BTreeSet<String>,
) -> ActivityDefinition {
    let coverage = subject.target().map(|target| {
        let TargetSelector::Block { range, .. } = target else {
            unreachable!()
        };
        TargetCoverage::Bytes(ByteCoverage {
            target_size: if range.length() == 24 { 24 } else { 4096 },
            requested: vec![*range],
            verified: vec![],
            native_holes: vec![],
            unknown: vec![*range],
            unreadable: vec![],
        })
    });
    let definition = ActivityDefinition {
        work: WorkIdentity {
            operation_id: if subject.target().is_some() {
                "verify-target"
            } else {
                "read-source"
            }
            .into(),
            adapter_id: "registered-source".into(),
            adapter_version: "registered-source/2".into(),
            goal_id: "inventory".into(),
            input_capability_versions: BTreeSet::from([canonical_identity(
                "target-control-input-v1",
                &subject,
            )
            .unwrap()]),
            selector_sha256: subject.selector_digest().unwrap(),
            version_witness_sha256: canonical_identity_digest(
                "target-control-version-v1",
                &subject,
            )
            .unwrap(),
            scope_witness_sha256: canonical_identity_digest(
                "binding-scope-v1",
                &source_scope_id(request).unwrap(),
            )
            .unwrap(),
            ordering: OrderingRequirement::Unordered,
            policy_version: "registered-range-v1".into(),
        },
        stage: if subject.target().is_some() {
            StructureStage::ReadVerification
        } else {
            StructureStage::SourceFreeze
        },
        subject,
        scope_id: source_scope_id(request).unwrap(),
        required_capabilities: BTreeSet::from([CapabilityKind::BlockRange]),
        requested_coverage: coverage,
        dependencies,
        parameters: serde_json::json!({}),
    };
    definition.validate().unwrap();
    definition
}
#[path = "runtime_report_test_ext.rs"]
pub mod runtime_report_test_ext;
use runtime_report_test_ext::RuntimeReportTestExt;
