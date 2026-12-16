#[path = "../../../structure-runtime/tests/support/structure_runtime_fixture.rs"]
mod runtime;

use std::{
    collections::BTreeSet,
    sync::{atomic::AtomicBool, Arc},
};

use app_services::import::StructureRunCapabilityPort;
use domain::evidence_lineage::{LineageDirection, LineageReadRequest};
use domain::{
    evidence_lineage::{
        AssertionDefinition, AssertionSemanticVersion, Confidence, EvidenceKind, EvidenceRef,
        EvidenceScope, ExecutionEvidenceLink, LineageRelationKind, ReceiptRef, SupportGroup,
        SupportMember, SupportSemantics, VerificationClaim, VerificationKind,
    },
    structure::{ByteRange, SourceCaptureRef, StructureGoal, StructureSubmission, TargetSelector},
};
use persistence_sqlite::repositories::AdjacencyQuery;
use persistence_sqlite::repositories::AssertionPublication;
use persistence_sqlite::repositories::CaseRepo;
use persistence_sqlite::repositories::EvidenceLineageRepo;
use persistence_sqlite::repositories::HeadExpectation;
use persistence_sqlite::repositories::LineagePageRequest;
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::StoredStructureReceipt;
use persistence_sqlite::repositories::StructureReceiptRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use persistence_sqlite::CaseWriteSession;
use source_kernel::source_db::ActiveCase;
use structure_runtime::runs::execute_structure_run;
use structure_runtime::runs::submit_structure_run;
use structure_runtime::runs::StructureRunExecution;
use structure_runtime::structure_runtime::{
    registered_source_seed, source_scope_id, ActivityDefinition,
};

pub struct Fixture {
    pub runtime: runtime::Fixture,
    pub capture: SourceCaptureRef,
    pub facts: Vec<AssertionSemanticVersion>,
    pub links: Vec<ExecutionEvidenceLink>,
    pub receipts: Vec<StoredStructureReceipt>,
}

#[derive(Default)]
pub struct PublishedIds {
    pub nodes: BTreeSet<String>,
    pub supports: BTreeSet<String>,
    pub facts: BTreeSet<String>,
    pub executions: BTreeSet<String>,
}

impl Fixture {
    pub fn new() -> Self {
        let mut runtime = runtime::Fixture::new();
        let bytes = (0..8192)
            .map(|index| (index % 251) as u8)
            .collect::<Vec<_>>();
        let capture = runtime.source("lineage-query-raw", &bytes);
        let mut request = runtime.request(vec![capture.clone()]);
        let seed = registered_source_seed(
            &runtime.connection,
            &capture,
            &source_scope_id(&request).unwrap(),
        )
        .unwrap();
        request.goals = BTreeSet::from([StructureGoal::RangeRead]);
        request.targets = [(0, 1024), (4096, 2048)]
            .into_iter()
            .map(|(start, length)| TargetSelector::Block {
                view_id: seed.capability.view_id.clone(),
                range: ByteRange::new(start, length).unwrap(),
            })
            .collect();
        let owner = submit_structure_run(
            &runtime.connection,
            &runtime.case_id,
            &StructureSubmission::from_registered(&request).unwrap(),
            "lineage-query",
            None,
        )
        .unwrap()
        .run
        .registration
        .owner;
        execute_structure_run(StructureRunExecution {
            connection: &mut runtime.connection,
            case_root: runtime.root.path(),
            active_case_id: &runtime.case_id,
            owner: &owner,
            cancel: &Arc::new(AtomicBool::new(false)),
            capabilities: &StructureRunCapabilityPort::ordinary(),
        })
        .unwrap();
        let records = StructureRunRepo::new(&runtime.connection)
            .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
            .unwrap()
            .entries;
        let repo = EvidenceLineageRepo::new(&runtime.connection);
        let mut facts = Vec::new();
        let mut links = Vec::new();
        let mut receipts = Vec::new();
        let mut selectors = BTreeSet::new();
        for record in records {
            let definition: ActivityDefinition =
                serde_json::from_value(record.registration.definition).unwrap();
            let selector = definition.subject.identity().unwrap();
            if !selectors.insert(selector.clone()) {
                continue;
            }
            let stored = StructureReceiptRepo::new(&runtime.connection)
                .get_for_run(
                    &owner,
                    record
                        .registration
                        .activity
                        .output_receipt
                        .as_ref()
                        .unwrap(),
                )
                .unwrap()
                .unwrap();
            let StoredStructureReceipt::Range(receipt) = &stored else {
                panic!("real RAW range execution must produce a range receipt");
            };
            assert_eq!(definition.work.adapter_id, "registered-source");
            assert_eq!(receipt.adapter_version, definition.work.adapter_version);
            assert_eq!(
                receipt.policy_version,
                evidence_access::structure_access::REGISTERED_READ_POLICY,
            );
            assert_ne!(receipt.policy_version, definition.work.policy_version);
            let range = receipt.ranges.ranges()[0];
            assert_eq!(
                receipt.output_sha256,
                infrastructure::hashing::sha256_bytes(
                    &bytes[range.start() as usize..range.end() as usize]
                ),
            );
            let reference = ReceiptRef::from_verification(receipt).unwrap();
            repo.record_receipt(&reference).unwrap();
            let subject =
                EvidenceRef::target(reference.generation().clone(), selector.clone()).unwrap();
            let scope = EvidenceScope::bytes(receipt.ranges.clone()).unwrap();
            let fact = definition_for(
                &format!("range:{selector}"),
                subject,
                vec![EvidenceRef::source_revision(capture.source.clone()).unwrap()],
                scope.clone(),
                &definition.work.adapter_version,
                &receipt.policy_version,
                serde_json::json!({"outputSha256":receipt.output_sha256}),
            );
            publish(&repo, &fact, LineageRelationKind::RequiredInput);
            let link = ExecutionEvidenceLink::new(
                EvidenceRef::assertion(fact.identity().clone()).unwrap(),
                owner.key.run_id.clone(),
                record.registration.activity.work_key,
                receipt.attempt.clone(),
                VerificationClaim::new(reference, VerificationKind::ContentDigest, scope, None)
                    .unwrap(),
            )
            .unwrap();
            repo.record_execution(&link, "system").unwrap();
            facts.push(fact);
            links.push(link);
            receipts.push(stored);
        }
        assert_eq!(facts.len(), 2);
        Self {
            runtime,
            capture,
            facts,
            links,
            receipts,
        }
    }

    pub fn active(&self) -> ActiveCase {
        ActiveCase::new(
            CaseRepo::new(&self.runtime.connection)
                .find_by_id(&self.runtime.case_id)
                .unwrap()
                .unwrap(),
            self.runtime.root.path().to_owned(),
            CaseWriteSession::open_existing(&self.runtime.root.path().join("app.db")).unwrap(),
        )
    }

    pub fn source(&self) -> EvidenceRef {
        EvidenceRef::source_revision(self.capture.source.clone()).unwrap()
    }

    pub fn fact_reference(&self, index: usize) -> EvidenceRef {
        EvidenceRef::assertion(self.facts[index].identity().clone()).unwrap()
    }

    pub fn published_ids(&self) -> PublishedIds {
        let references = std::iter::once(self.source())
            .chain(
                self.facts
                    .iter()
                    .map(|fact| fact.definition().subject.clone()),
            )
            .collect::<Vec<_>>();
        let repository = EvidenceLineageRepo::new(&self.runtime.connection);
        let snapshot = repository.snapshot(&self.capture.source.case_id).unwrap();
        let mut result = PublishedIds::default();
        let mut execution_subjects = Vec::new();
        for reference in &references {
            result.nodes.insert(reference.canonical_id().unwrap());
            if reference.kind() == EvidenceKind::Target {
                execution_subjects.push(reference.clone());
            }
            let page = repository
                .adjacent(&AdjacencyQuery {
                    subject: reference,
                    direction: LineageDirection::Forward,
                    relations: &[],
                    snapshot: &snapshot,
                    page: LineagePageRequest::default(),
                })
                .unwrap();
            assert!(page.next.is_none());
            for link in page.items {
                assert!(references.contains(&link.subject));
                result.supports.insert(link.id);
                if result.facts.insert(link.assertion.version_id().to_owned()) {
                    execution_subjects.push(EvidenceRef::assertion(link.assertion).unwrap());
                }
            }
        }
        for subject in execution_subjects {
            let page = repository
                .executions(&subject, &snapshot, LineagePageRequest::default())
                .unwrap();
            assert!(page.next.is_none());
            result
                .executions
                .extend(page.items.into_iter().map(|link| link.id().to_owned()));
        }
        result
    }

    pub fn metadata_fact(
        &self,
        key: &str,
        subject: EvidenceRef,
        input: EvidenceRef,
        relation: LineageRelationKind,
    ) -> AssertionSemanticVersion {
        self.metadata_fact_with_inputs(key, subject, vec![input], relation)
    }

    pub fn metadata_fact_with_inputs(
        &self,
        key: &str,
        subject: EvidenceRef,
        inputs: Vec<EvidenceRef>,
        relation: LineageRelationKind,
    ) -> AssertionSemanticVersion {
        let fact = definition_for(
            key,
            subject,
            inputs,
            EvidenceScope::subject(),
            "registered-metadata/1",
            "metadata-query/1",
            serde_json::json!({"registered":true}),
        );
        publish(
            &EvidenceLineageRepo::new(&self.runtime.connection),
            &fact,
            relation,
        );
        fact
    }
}

pub fn request(subject: &EvidenceRef) -> LineageReadRequest {
    let request = LineageReadRequest {
        subject: subject.clone(),
        direction: LineageDirection::Reverse,
        relations: vec![],
        max_depth: 8,
        max_nodes: 64,
        max_edges: 64,
        page_size: 64,
        page_bytes: 1024 * 1024,
        include_execution: true,
        cursor: None,
    };
    request.validate().unwrap();
    request
}

fn definition_for(
    key: &str,
    subject: EvidenceRef,
    inputs: Vec<EvidenceRef>,
    scope: EvidenceScope,
    parser: &str,
    policy: &str,
    payload: serde_json::Value,
) -> AssertionSemanticVersion {
    let group = SupportGroup::new(
        scope.clone(),
        SupportSemantics::AllRequired,
        inputs
            .iter()
            .map(|input| {
                SupportMember::new(input.clone(), "read-source", scope.clone(), None).unwrap()
            })
            .collect(),
    )
    .unwrap();
    AssertionSemanticVersion::new(AssertionDefinition {
        case_id: subject.case_id().into(),
        logical_key: key.into(),
        subject,
        predicate: "verified-source".into(),
        scope,
        native_versions: vec![],
        fixed_inputs: inputs,
        support_groups: vec![group],
        confidence: Confidence::Candidate,
        assessment_rule: "registered-query/1".into(),
        parser_id: "registered-source".into(),
        parser_version: parser.into(),
        policy_version: policy.into(),
        payload,
    })
    .unwrap()
}

fn publish(
    repo: &EvidenceLineageRepo<'_, persistence_sqlite::ReadWrite>,
    fact: &AssertionSemanticVersion,
    relation: LineageRelationKind,
) {
    repo.publish(&AssertionPublication {
        version: fact,
        relation,
        head: HeadExpectation::Absent,
        actor_id: "system",
        projections: &[],
    })
    .unwrap();
}
