use crate::{
    analysis_results, catalog_fixture as fixture, discovery_fixture as discovery, lineage_query,
};
#[path = "../support/native_member_claims.rs"]
mod member_claims;

use domain::evidence_lineage::{EvidenceRef, ReceiptRef};
use import_core::processing::ImportAnalysisMode;
use std::collections::BTreeSet;
use structure_runtime::structure_runtime::native_source_seed;
use structure_runtime::structure_runtime::register_native_catalog;
use structure_runtime::structure_runtime::register_native_discovery;
use structure_runtime::structure_runtime::register_selected_native_processing;
use structure_runtime::structure_runtime::run;
use structure_runtime::structure_runtime::source_scope_id;
use structure_runtime::structure_runtime::ExecutableRegistry;
use structure_runtime::structure_runtime::NativeProcessingSelection;
use structure_runtime::structure_runtime::RuntimeStart;

#[test]
fn real_artifacts_reverse_through_md_lvm_versions_to_both_original_pvs() {
    verify_derived_processing(false);
}

#[test]
fn derived_timeline_events_keep_parent_proof_after_case_reopen() {
    verify_derived_processing(true);
}

fn verify_derived_processing(timeline: bool) {
    let started = std::time::Instant::now();
    let mut case = fixture::Fixture::new();
    let parents = discovery::images(&mut case, "lvm-native/analysis-parents", "pv", 2);
    eprintln!(
        "stage-e native parents prepared_ms={}",
        started.elapsed().as_millis()
    );
    let mut request = case.request(parents.clone());
    request
        .goals
        .insert(domain::structure::StructureGoal::Analyze);
    request.analysis_profiles.insert(
        if timeline {
            "native-import"
        } else {
            "native-artifacts"
        }
        .into(),
    );
    request.resource_policy.active_work_items = 128;
    request.resource_policy.page_rows = 4;
    request.resource_policy.cpu = source_kernel::resources::default_cpu_budget() as u32;
    request.resource_policy.readers = u32::MAX;
    request.resource_policy.handles = u32::MAX;
    request.resource_policy.io_domains = u32::MAX;
    let owner = case.running(&request, "native-artifact-parents");
    let mut registry = ExecutableRegistry::new(32).unwrap();
    register_native_discovery(&mut registry).unwrap();
    register_native_catalog(&mut registry, vec![], None, None).unwrap();
    register_selected_native_processing(
        &mut registry,
        vec![],
        structure_runtime::structure_runtime::NativeProcessingSettings {
            analysis_mode: ImportAnalysisMode::MetadataOnly,
            max_workers: None,
            projection_policy: Default::default(),
        },
        if timeline {
            NativeProcessingSelection::All
        } else {
            NativeProcessingSelection::Artifacts
        },
        Default::default(),
        None,
    )
    .unwrap();
    let scope = source_scope_id(&request).unwrap();
    let seeds = parents
        .iter()
        .map(|capture| native_source_seed(&case.connection, capture, &scope).unwrap())
        .collect();
    let report = run(
        RuntimeStart {
            connection: &mut case.connection,
            case_root: case.root.path(),
            request: &request,
            registry: &registry,
            owner: &owner,
            submission: &domain::structure::StructureSubmission::from_registered(&request).unwrap(),
            cancel: &case.cancel,
        },
        seeds,
        vec![],
    )
    .unwrap();
    eprintln!(
        "stage-e native runtime_ms={}",
        started.elapsed().as_millis()
    );
    if timeline {
        assert!(
            report.goal_results.iter().any(|goal| goal.goal
                == domain::structure::StructureGoal::Analyze
                && goal.status == domain::structure::TargetStatus::Verified),
            "the reconstructed filesystem must complete analysis"
        );
        let result = report
            .analysis_results
            .values()
            .find(|result| result.details["kind"] == "timeline")
            .expect("derived source must publish a timeline result");
        assert_derived_timeline_parents(&case, &result.receipt, &parents);
        return;
    }
    assert!(
        report
            .goal_results
            .iter()
            .all(|goal| goal.status == domain::structure::TargetStatus::Verified),
        "{:?}",
        report.goal_results
    );
    assert_frozen_pv_queries(&case, &owner, &report, &parents);
    let results = analysis_results::read(
        &case.connection,
        case.root.path(),
        &owner,
        "native-processing",
    );
    let result = results
        .iter()
        .find(|result| result.output["kind"] == "artifacts")
        .expect("native filesystem parser must publish real Artifacts");
    let processing: structure_runtime::runs::NativeProcessingResult =
        serde_json::from_value(result.output.clone()).unwrap();
    assert!(processing.is_complete());
    let native = persistence_source::runtime::open_source_read_only(
        case.root.path(),
        &result.receipt.source_revision.source_id,
    )
    .unwrap();
    let snapshot = native.snapshot();
    let generation = ReceiptRef::from_snapshot(&result.receipt)
        .unwrap()
        .generation()
        .clone();
    let mut cursor = None;
    let mut count = 0;
    let mut versions = BTreeSet::new();
    let mut command = false;
    loop {
        let page = native
            .artifact_list_by_source_bounded(
                &snapshot,
                &result.receipt.source_revision.source_id,
                cursor.as_deref(),
                4,
                1024 * 1024,
            )
            .unwrap();
        for record in page.records {
            command |= serde_json::to_string(&record.attrs)
                .unwrap()
                .contains("whoami");
            let artifact =
                EvidenceRef::artifact(generation.clone(), domain::ArtifactId(record.id)).unwrap();
            let file = EvidenceRef::file(
                generation.clone(),
                domain::FileEntryId(record.source_object_id.unwrap()),
            )
            .unwrap();
            lineage_query::assert_artifact_file(&case.connection, &artifact, &file);
            versions.extend(lineage_query::assert_automatic_sources(
                &case.connection,
                &artifact,
                &parents,
                &result.receipt.id,
            ));
            count += 1;
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    assert!(count >= 3);
    assert!(command);
    assert_eq!(versions.len(), 1);
    assert_derived_artifact_archive(&case, &result.receipt, count as u64, &versions);
    assert_derived_namespace_archive(&case, &result.receipt.source_revision);
    assert_member_facts(&mut case, &result.receipt.source_revision);
    eprintln!(
        "stage-e native artifacts={count} object_versions={} complete_ms={}",
        versions.len(),
        started.elapsed().as_millis()
    );
}

fn assert_derived_artifact_archive(
    case: &fixture::Fixture,
    receipt: &domain::structure::SnapshotAnalysisReceipt,
    artifact_count: u64,
    object_versions: &BTreeSet<String>,
) {
    use persistence_sqlite::{
        repositories::{EvidenceLineageRepo, LineageRepoError},
        CaseReadSession, CaseWriteSession, DbError,
    };
    let source = &receipt.source_revision;
    let reopened = CaseReadSession::open(&case.root.path().join("app.db")).unwrap();
    let archives = EvidenceLineageRepo::new(&reopened)
        .archives(&source.case_id, i64::MAX as u64)
        .unwrap();
    let archive = archives
        .iter()
        .find(|entry| entry.seal.kind == "native-processing" && entry.seal.receipt_id == receipt.id)
        .expect("derived artifacts must use the archive");
    let repo = EvidenceLineageRepo::new(&reopened);
    let mut competing_writer =
        CaseWriteSession::open_existing(&case.root.path().join("app.db")).unwrap();
    competing_writer
        .with_immediate_tx(|tx| -> Result<(), LineageRepoError> {
            assert!(matches!(
                EvidenceLineageRepo::new(tx).prepare_archive_registration(
                    &source.case_id,
                    archive.seal.clone(),
                    &std::sync::atomic::AtomicBool::new(false),
                    32 * 1024,
                ),
                Err(LineageRepoError::Binding(
                    "archive verification requires no case transaction"
                ))
            ));
            // Archive verification must finish even when another connection
            // owns SQLite's write lock.
            repo.prepare_archive_registration(
                &source.case_id,
                archive.seal.clone(),
                &std::sync::atomic::AtomicBool::new(false),
                32 * 1024,
            )?;
            Ok(())
        })
        .unwrap();
    assert!(matches!(
        repo.prepare_archive_registration(
            &source.case_id,
            archive.seal.clone(),
            &std::sync::atomic::AtomicBool::new(true),
            32 * 1024,
        ),
        Err(LineageRepoError::Database(DbError::ReadCancelled))
    ));
    let mut incorrect_seal = archive.seal.clone();
    incorrect_seal.index_digest = "0".repeat(64);
    assert!(matches!(
        repo.prepare_archive_registration(
            &source.case_id,
            incorrect_seal,
            &std::sync::atomic::AtomicBool::new(false),
            32 * 1024,
        ),
        Err(LineageRepoError::Conflict("archive seal"))
    ));
    let mut artifacts = 0;
    for ordinal in 1..=archive.seal.count {
        let proof =
            persistence_source::lineage_archive_inclusion_proof(case.root.path(), archive, ordinal)
                .unwrap();
        let version = &proof.record.version;
        let definition = version.definition();
        if definition.subject.kind() != domain::evidence_lineage::EvidenceKind::Artifact {
            continue;
        }
        assert!(!definition.native_versions.is_empty());
        let mappings: Vec<_> = definition
            .fixed_inputs
            .iter()
            .filter_map(EvidenceRef::object_version_id)
            .collect();
        assert_eq!(mappings.len(), 1);
        assert!(object_versions.contains(&mappings[0].0));
        assert!(persistence_sqlite::test_fixtures::stored_version(
            &reopened,
            &source.case_id,
            version.identity().version_id(),
        )
        .is_err_and(|error| {
            persistence_sqlite::test_fixtures::is_missing_required_row_error(&error)
        }));
        artifacts += 1;
    }
    assert_eq!(artifacts, artifact_count);
}

fn assert_derived_timeline_parents(
    case: &fixture::Fixture,
    receipt: &domain::structure::SnapshotAnalysisReceipt,
    originals: &[domain::structure::SourceCaptureRef],
) {
    use domain::evidence_lineage::LineageDirection;
    use persistence_source::store::TimelineParentKind;
    use persistence_sqlite::{
        repositories::{AdjacencyQuery, EvidenceLineageRepo, LineagePageRequest},
        CaseReadSession,
    };

    let source = &receipt.source_revision;
    let generation = ReceiptRef::from_snapshot(receipt)
        .unwrap()
        .generation()
        .clone();
    let native =
        persistence_source::runtime::open_source_read_only(case.root.path(), &source.source_id)
            .unwrap();
    let native_snapshot = native.snapshot();
    let reopened = CaseReadSession::open(&case.root.path().join("app.db")).unwrap();
    let repo = EvidenceLineageRepo::new(&reopened);
    let snapshot = repo.snapshot(&source.case_id).unwrap();
    let archives = repo.archives(&source.case_id, i64::MAX as u64).unwrap();
    let archive = archives
        .iter()
        .find(|entry| entry.seal.kind == "native-processing" && entry.seal.receipt_id == receipt.id)
        .expect("derived timeline details must be archived");
    let mut seen = 0usize;
    let mut cursor = None;
    loop {
        let page = native
            .timeline_scan_by_source_bounded(
                &native_snapshot,
                &source.source_id,
                cursor.as_deref(),
                4,
                1024 * 1024,
            )
            .unwrap();
        for event in page.records {
            let input = match event.parent_kind {
                TimelineParentKind::File => EvidenceRef::file(
                    generation.clone(),
                    domain::FileEntryId(event.source_object_id),
                ),
                TimelineParentKind::Artifact => EvidenceRef::artifact(
                    generation.clone(),
                    domain::ArtifactId(event.source_object_id),
                ),
                TimelineParentKind::SourceRevision => EvidenceRef::source_revision(source.clone()),
            }
            .unwrap();
            let subject =
                EvidenceRef::timeline(generation.clone(), domain::TimelineEventId(event.id))
                    .unwrap();
            let edges = repo
                .adjacent(&AdjacencyQuery {
                    subject: &subject,
                    direction: LineageDirection::Reverse,
                    relations: &[],
                    snapshot: &snapshot,
                    page: LineagePageRequest::default(),
                })
                .unwrap();
            assert!(edges.next.is_none());
            assert_eq!(edges.items.len(), 1);
            assert_eq!(edges.items[0].input, input);
            assert!(edges.items[0].required);
            assert!(
                persistence_sqlite::test_fixtures::stored_version(
                    &reopened,
                    &source.case_id,
                    edges.items[0].assertion.version_id(),
                )
                .is_err_and(|error| {
                    persistence_sqlite::test_fixtures::is_missing_required_row_error(&error)
                }),
                "archived timeline facts must not also be written to SQLite"
            );
            lineage_query::assert_automatic_sources(&reopened, &subject, originals, &receipt.id);
            seen += 1;
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    assert!(
        seen > 0,
        "derived processing fixture must emit timeline events"
    );
    assert_eq!(archive.seal.count, seen as u64);
}

fn assert_derived_namespace_archive(
    case: &fixture::Fixture,
    source: &domain::structure::SourceRevisionRef,
) {
    use persistence_sqlite::{repositories::EvidenceLineageRepo, CaseReadSession};

    let reopened = CaseReadSession::open(&case.root.path().join("app.db")).unwrap();
    let repo = EvidenceLineageRepo::new(&reopened);
    let archives = repo.archives(&source.case_id, i64::MAX as u64).unwrap();
    let namespace = archives
        .iter()
        .find(|entry| {
            entry.seal.source_id == source.source_id
                && entry.seal.revision == source.revision
                && entry.seal.kind == "namespace"
        })
        .expect("derived namespace archive registration");
    assert!(repo.verify_archives(&source.case_id).unwrap() >= namespace.seal.count);
    let proof = persistence_source::lineage_archive_inclusion_proof(case.root.path(), namespace, 1)
        .unwrap();
    let definition = proof.record.version.definition();
    assert_eq!(definition.predicate, "native-namespace-record");
    assert_eq!(
        definition.fixed_inputs,
        [EvidenceRef::source_revision(source.clone()).unwrap()]
    );
    let identity = proof.record.version.identity();
    let stored = repo
        .version(&source.case_id, identity.version_id())
        .unwrap()
        .unwrap();
    assert_eq!(stored.ledger_sequence, namespace.sequence);
    assert_eq!(stored.version.identity(), identity);
}

fn assert_member_facts(case: &mut fixture::Fixture, source: &domain::structure::SourceRevisionRef) {
    use persistence_sqlite::repositories::AdjacencyQuery;
    use persistence_sqlite::repositories::EvidenceLineageRepo;
    use persistence_sqlite::repositories::LineagePageRequest;
    let (members, member_facts) = {
        let repo = EvidenceLineageRepo::new(&case.connection);
        let object =
            source_kernel::source_runtime::object_version_for_revision(&case.connection, source)
                .unwrap()
                .unwrap();
        let subject = EvidenceRef::object_version(&case.case_id.0, object.id).unwrap();
        let snapshot = repo.snapshot(&case.case_id.0).unwrap();
        let mut cursor = None;
        let mut facts = BTreeSet::new();
        let mut members = BTreeSet::new();
        let mut member_facts = Vec::new();
        loop {
            let page = repo
                .adjacent(&AdjacencyQuery {
                    subject: &subject,
                    direction: domain::evidence_lineage::LineageDirection::Reverse,
                    relations: &[],
                    snapshot: &snapshot,
                    page: LineagePageRequest {
                        cursor,
                        ..Default::default()
                    },
                })
                .unwrap();
            for link in page.items {
                if !facts.insert(link.assertion.version_id().to_owned()) {
                    continue;
                }
                let fact = repo
                    .version(&case.case_id.0, link.assertion.version_id())
                    .unwrap()
                    .unwrap()
                    .version;
                if fact.definition().predicate == "native-derived-member" {
                    assert!(!fact.definition().native_versions.is_empty());
                    assert_eq!(fact.definition().payload["origin"]["kind"], "lvm");
                    members.insert(
                        fact.definition().payload["origin"]["lv_uuid"]
                            .as_str()
                            .unwrap()
                            .to_owned(),
                    );
                    member_facts.push(fact);
                }
            }
            cursor = page.next;
            if cursor.is_none() {
                break;
            }
        }
        (members, member_facts)
    };
    for fact in member_facts {
        member_claims::assert_mutations_rejected(&mut case.connection, case.root.path(), &fact);
    }
    let expected: serde_json::Value = serde_json::from_slice(
        &std::fs::read(
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../testdata/fixtures/public-small/lvm-native/analysis-parents/lvs.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let expected = expected["report"][0]["seg"]
        .as_array()
        .unwrap()
        .iter()
        .map(|volume| {
            evidence_access::datasource_service::normalize_lvm_uuid_for_match(
                volume["lv_uuid"].as_str().unwrap(),
            )
        })
        .collect::<BTreeSet<_>>();
    assert_eq!(
        members
            .into_iter()
            .map(|uuid| evidence_access::datasource_service::normalize_lvm_uuid_for_match(&uuid))
            .collect::<BTreeSet<_>>(),
        expected
    );
}

fn assert_frozen_pv_queries(
    case: &fixture::Fixture,
    owner: &domain::structure::RunOwner,
    report: &structure_runtime::structure_runtime::RuntimeReport,
    parents: &[domain::structure::SourceCaptureRef],
) {
    use persistence_sqlite::repositories::DataSourceRepo;
    use persistence_sqlite::repositories::StructureRunRepo;
    let failures = report
        .activities
        .iter()
        .filter(|activity| activity.failure.is_some())
        .collect::<Vec<_>>();
    assert_eq!(failures.len(), 2);
    for activity in failures {
        assert_eq!(
            activity.failure,
            Some(domain::structure::TargetFailure::MissingEvidence {
                requirement: domain::structure::EvidenceRequirement::ReferencedContent,
            })
        );
        let stored = StructureRunRepo::new(&case.connection)
            .get_activity(&owner.key, &owner.attempt_id, &activity.work_key)
            .unwrap()
            .unwrap();
        let definition: structure_runtime::structure_runtime::ActivityDefinition =
            serde_json::from_value(stored.registration.definition).unwrap();
        let source = domain::DataSourceId(
            definition
                .subject
                .source()
                .unwrap()
                .source
                .source_id
                .clone(),
        );
        let sources = DataSourceRepo::new(&case.connection);
        assert!(parents
            .iter()
            .any(|parent| parent.source.source_id == source.0));
        assert!(definition.work.operation_id.starts_with("query-published-"));
        assert_eq!(
            sources.source_kind(&source).unwrap(),
            domain::DataSourceKind::Raw
        );
        assert_eq!(
            sources.find_storage(&source).unwrap().unwrap().import_state,
            "frozen"
        );
    }
}
