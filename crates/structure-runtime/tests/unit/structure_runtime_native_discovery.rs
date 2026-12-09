use crate as structure_runtime;
#[path = "../support/capability_index_test_ext.rs"]
mod capability_index_test_ext;
#[path = "../support/native_catalog_runtime_fixture.rs"]
mod catalog_fixture;
#[path = "../support/native_catalog_runtime_input.rs"]
mod catalog_input;
#[path = "../support/native_discovery_fixture.rs"]
mod fixture;

use std::{collections::BTreeMap, sync::Mutex};

use capability_index_test_ext::CapabilityIndexTestExt;
use domain::structure::{canonical_identity, StructureBootstrapSourceKind, StructureGoal};
use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;
use structure_runtime::structure_runtime::{
    frontier::{self, CapabilityIndex},
    native_discovery::{
        native_source_seed, register_native_discovery, NativeObservationKind, NativeStoragePlan,
    },
    run, source_scope_id, BindingContext, BindingDecision, ExecutableRegistry,
    NativeActivityResult, RuntimeStart,
};

static NATIVE_BUDGET: Mutex<()> = Mutex::new(());

fn runtime(
    fixture: &catalog_fixture::Fixture,
    captures: Vec<domain::structure::SourceCaptureRef>,
    name: &str,
) -> structure_runtime::structure_runtime::RuntimeReport {
    let request = fixture.request(captures);
    let owner = fixture.running(&request, name);
    let scope = source_scope_id(&request).unwrap();
    let seeds = request
        .source_scope
        .iter()
        .map(|capture| native_source_seed(&fixture.connection, capture, &scope).unwrap())
        .collect();
    let mut registry = ExecutableRegistry::new(8).unwrap();
    register_native_discovery(&mut registry).unwrap();
    run(
        RuntimeStart {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            registry: &registry,
            owner: &owner,
            submission: &domain::structure::StructureSubmission::from_registered(&request).unwrap(),
            cancel: &fixture.cancel,
        },
        seeds,
        vec![],
    )
    .unwrap()
}

#[test]
fn an_unmatched_actual_raw_probe_keeps_its_observation_without_publishing_a_catalog() {
    let _budget = NATIVE_BUDGET.lock().unwrap();
    let fixture = catalog_fixture::Fixture::new();
    let path = fixture.root.path().join("unmatched.raw");
    std::fs::write(&path, [0; 8192]).unwrap();
    let capture = fixture::freeze(&fixture, &path, StructureBootstrapSourceKind::RawFile);
    let report = runtime(&fixture, vec![capture.clone()], "unmatched-probe");
    assert_eq!(report.activities.len(), 1);
    assert_eq!(
        report.activities[0].state,
        domain::structure::ActivityState::Succeeded
    );
    assert!(report.activities[0].output_receipt.is_some());
    let NativeActivityResult::Observation(observation) =
        report.native_results.values().next().unwrap()
    else {
        panic!("unmatched bytes retain their real probe observation");
    };
    assert_eq!(observation.kind, NativeObservationKind::Probe);
    assert_eq!(observation.probe["catalogCandidate"], false);
    let ranges: domain::structure::ByteRangeSet =
        serde_json::from_value(observation.probe["readRanges"].clone()).unwrap();
    assert!(ranges.covered_bytes() > 0);
    assert!(report
        .target_results
        .iter()
        .all(|result| result.status != domain::structure::TargetStatus::Verified));
    assert!(
        persistence_sqlite::repositories::catalog_publication_repo::CatalogPublicationRepo::new(
            &fixture.connection,
        )
        .find(&domain::DataSourceId(capture.source.source_id))
        .unwrap()
        .is_none()
    );
}

#[test]
fn raw_and_public_e01_probe_keep_actual_capture_and_snapshot_receipt() {
    let _budget = NATIVE_BUDGET.lock().unwrap();
    for (name, kind) in [
        ("raw/tiny.raw", StructureBootstrapSourceKind::RawFile),
        ("e01/tiny.E01", StructureBootstrapSourceKind::E01File),
    ] {
        let fixture = catalog_fixture::Fixture::new();
        let path = fixture.root.path().join("evidence").with_extension(
            if kind == StructureBootstrapSourceKind::RawFile {
                "raw"
            } else {
                "E01"
            },
        );
        std::fs::copy(
            fixture::repository()
                .join("testdata/fixtures/public-small")
                .join(name),
            &path,
        )
        .unwrap();
        let capture = fixture::freeze(&fixture, &path, kind);
        let report = runtime(&fixture, vec![capture.clone()], "physical-probe");
        let (key, observation) = report
            .native_results
            .iter()
            .find_map(|(key, result)| match result {
                NativeActivityResult::Observation(result)
                    if result.kind == NativeObservationKind::Probe =>
                {
                    Some((key, result))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("probe results: {:?}", report.activities));
        assert_eq!(observation.capture, capture);
        let ranges: domain::structure::ByteRangeSet =
            serde_json::from_value(observation.probe["readRanges"].clone()).unwrap();
        let domain::structure::TargetCoverage::Bytes(input) =
            &observation.inputs[0].capability.coverage
        else {
            panic!("physical probes retain byte coverage");
        };
        assert_eq!(ranges.target_size(), input.target_size);
        assert!(ranges.covered_bytes() > 0);
        let (_, source) = SourceRevisionRepo::new(&fixture.connection)
            .current(&capture.source.case_id, &capture.source.source_id)
            .unwrap();
        assert_eq!(ranges.target_size(), source.logical_size);
        assert!(ranges
            .ranges()
            .iter()
            .all(|range| range.end() <= source.logical_size));
        assert!(observation.probe.get("mappedReadReceipt").is_none());
        if kind == StructureBootstrapSourceKind::E01File {
            assert!(
                observation.probe["mappedReadMetrics"]["storedBytes"]
                    .as_u64()
                    .unwrap()
                    > 0
            );
        }
        let activity = report
            .activities
            .iter()
            .find(|activity| &activity.work_key == key)
            .unwrap();
        let saved = persistence_source::analysis_results::read_analysis_result_with_scope(
            fixture.root.path(),
            &capture.source,
            activity.output_receipt.as_deref().unwrap(),
            persistence_source::analysis_results::AnalysisResultScope::VerifiedPhysical,
        )
        .unwrap();
        assert_eq!(
            saved.output["probe"]["readRanges"],
            observation.probe["readRanges"]
        );
        assert_eq!(
            saved.receipt.input_capability_ids,
            activity.input_capability_ids
        );
        observation
            .validate_stored(&fixture.connection, fixture.root.path(), &fixture.cancel)
            .unwrap();
        assert!(report.target_results.is_empty());
        assert!(report
            .activities
            .iter()
            .all(|activity| activity.state == domain::structure::ActivityState::Succeeded));
    }
}

#[test]
fn native_probe_is_not_bound_for_a_range_only_request() {
    let _budget = NATIVE_BUDGET.lock().unwrap();
    let fixture = catalog_fixture::Fixture::new();
    let input = fixture.input("range-only");
    let mut request = fixture.request(vec![input.capture.clone()]);
    request.goals = std::collections::BTreeSet::from([StructureGoal::RangeRead]);
    let seed = native_source_seed(
        &fixture.connection,
        &input.capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    let mut capabilities = CapabilityIndex::new(8).unwrap();
    capabilities.publish(seed.clone()).unwrap();
    let captures = BTreeMap::from([(
        canonical_identity("source-capture-v1", &input.capture).unwrap(),
        input.capture,
    )]);
    let mut registry = ExecutableRegistry::new(8).unwrap();
    register_native_discovery(&mut registry).unwrap();
    let handler = registry
        .get("native-probe-physical", "probe-native-source")
        .unwrap();
    assert!(matches!(
        handler
            .bind(&BindingContext {
                request: &request,
                changed: &seed,
                capabilities: &capabilities,
                admitted_captures: &captures,
                source_queries: None,
            })
            .unwrap(),
        BindingDecision::NotMatched
    ));
}

fn assert_native(profile: &str, prefix: &str, expected: &str) {
    let fixture = catalog_fixture::Fixture::new();
    let captures = fixture::images(&fixture, profile, prefix, 2);
    let report = runtime(&fixture, captures.clone(), expected);
    let derived = report
        .native_results
        .values()
        .filter_map(|result| match result {
            NativeActivityResult::Derived(result) => Some(result),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(!derived.is_empty(), "{:?}", report.activities);
    let result = derived
        .into_iter()
        .find(|result| {
            matches!(
                (&result.plan.plan, expected),
                (NativeStoragePlan::Md(_), "md")
                    | (NativeStoragePlan::Lvm(_), "lvm")
                    | (NativeStoragePlan::Btrfs(_), "btrfs")
            )
        })
        .unwrap();
    assert_eq!(result.parents.len(), 2);
    assert!(result
        .parents
        .iter()
        .all(|parent| captures.contains(&parent.capture)));
    result
        .validate_stored(&fixture.connection, fixture.root.path(), &fixture.cancel)
        .unwrap();
    assert_eq!(
        SourceRevisionRepo::new(&fixture.connection)
            .inputs(&fixture.case_id.0, &result.capture.source.source_id)
            .unwrap()
            .len(),
        2,
    );
    if expected == "btrfs" {
        let locator = result.namespace.as_ref().unwrap();
        let mut namespace = locator.open(fixture.root.path()).unwrap();
        let page = namespace.page(None).unwrap();
        assert!(!page.entries.is_empty());
    } else {
        let observation = report
            .native_results
            .values()
            .find_map(|native| match native {
                NativeActivityResult::Observation(observation)
                    if observation.capture == result.capture
                        && observation.kind == NativeObservationKind::Probe =>
                {
                    Some(observation)
                }
                _ => None,
            })
            .unwrap();
        let input: evidence_access::source_runtime::collection_input::CollectionInput =
            serde_json::from_value(observation.probe["collectionInput"].clone()).unwrap();
        let evidence_access::source_runtime::collection_input::CollectionInput::MappedVersion(
            mapped,
        ) = &input
        else {
            panic!("derived native input must retain its mapped version")
        };
        assert_eq!(mapped.version, result.version);
        assert_eq!(mapped.capture, result.capture);
        let identity_json = serde_json::to_value(&input).unwrap();
        assert_eq!(identity_json["identityKind"], "mapped_version_v1");
        assert!(identity_json.get("logicalSha256").is_none());
        assert_eq!(
            serde_json::from_value::<
                evidence_access::source_runtime::collection_input::CollectionInput,
            >(identity_json.clone())
            .unwrap(),
            input
        );
        for field in [
            "identityKind",
            "capture",
            "version",
            "dependencyRevisions",
            "mapping",
        ] {
            let mut malformed = identity_json.clone();
            malformed.as_object_mut().unwrap().remove(field);
            assert!(serde_json::from_value::<
                evidence_access::source_runtime::collection_input::CollectionInput,
            >(malformed)
            .is_err());
        }
        let mut malformed = identity_json.clone();
        malformed["identityKind"] = "unrecognized".into();
        assert!(serde_json::from_value::<
            evidence_access::source_runtime::collection_input::CollectionInput,
        >(malformed)
        .is_err());
        let mut malformed = identity_json;
        malformed["version"]["mappingSha256"] = "a".repeat(64).into();
        assert!(serde_json::from_value::<
            evidence_access::source_runtime::collection_input::CollectionInput,
        >(malformed)
        .is_err());
        let receipt: domain::structure::VerificationReceipt =
            serde_json::from_value(observation.probe["mappedReadReceipt"].clone()).unwrap();
        assert_eq!(receipt.source_revision, result.capture.source);
        assert_eq!(receipt.target_fingerprint, result.version.mapping_sha256);
        assert_eq!(receipt.dependency_revisions, mapped.dependency_revisions);
        assert_eq!(receipt.ranges.target_size(), result.logical_size);
        assert!(receipt.bytes_verified > 0 && receipt.bytes_verified < result.logical_size);
        let stored_bytes = observation.probe["mappedReadMetrics"]["storedBytes"]
            .as_u64()
            .unwrap();
        assert!(
            stored_bytes > 0 && stored_bytes < result.logical_size,
            "probe read {stored_bytes} stored bytes for {} logical bytes",
            result.logical_size
        );
        observation
            .validate_stored(&fixture.connection, fixture.root.path(), &fixture.cancel)
            .unwrap();
        let restored =
            evidence_access::datasource_service::FrozenCollectionSource::restore_derived(
                &fixture.connection,
                fixture.root.path(),
                &result.capture,
                &input.identity_sha256().unwrap(),
                &fixture.cancel,
            )
            .unwrap();
        assert_eq!(restored.identity(), &input);
        let control = persistence_source::control::open_registered_source_db_read_only(
            &fixture.connection,
            fixture.root.path(),
            &domain::DataSourceId(result.capture.source.source_id.clone()),
        )
        .unwrap();
        assert!(
            persistence_source::repositories::physical_content_repo::read_physical_content_binding(
                &control,
                &result.capture.source
            )
            .is_err()
        );
    }
    let mut modified = result.clone();
    modified.parents.pop();
    assert!(modified
        .validate_stored(&fixture.connection, fixture.root.path(), &fixture.cancel)
        .is_err());
    let mut incomplete = result.clone();
    incomplete.parents.pop();
    incomplete.plan.parents.pop();
    incomplete.version.parent_source_revisions.pop();
    assert!(incomplete
        .validate_stored(&fixture.connection, fixture.root.path(), &fixture.cancel)
        .is_err());
    let mut foreign = result.clone();
    foreign.parents[0].capture.source.case_id = uuid::Uuid::new_v4().to_string();
    foreign.plan.parents = foreign.parents.clone();
    assert!(foreign
        .validate_stored(&fixture.connection, fixture.root.path(), &fixture.cancel)
        .is_err());
    let mut duplicate = result.clone();
    duplicate.parents.push(duplicate.parents[0].clone());
    duplicate.plan.parents = duplicate.parents.clone();
    assert!(duplicate
        .validate_stored(&fixture.connection, fixture.root.path(), &fixture.cancel)
        .is_err());
    let path = fixture.root.path().join("outside-selected-scope.raw");
    std::fs::write(&path, [0x37; 8192]).unwrap();
    let outside = fixture::freeze(&fixture, &path, StructureBootstrapSourceKind::RawFile);
    let scope = source_scope_id(&fixture.request(captures.clone())).unwrap();
    let outside_capability = native_source_seed(&fixture.connection, &outside, &scope).unwrap();
    let mut expanded = result.clone();
    expanded.parents.push(
        structure_runtime::structure_runtime::native_discovery::NativeInputBinding {
            capture: outside.clone(),
            capability: outside_capability.capability.clone(),
        },
    );
    expanded.plan.parents = expanded.parents.clone();
    expanded
        .version
        .parent_source_revisions
        .push(outside.source.clone());
    assert!(expanded
        .validate_stored(&fixture.connection, fixture.root.path(), &fixture.cancel)
        .is_err());
    assert!(!captures.contains(&outside));
    assert!(report.activities.iter().all(|activity| !activity
        .input_capability_ids
        .contains(&outside_capability.capability.id)));
    let ancestors = SourceRevisionRepo::new(&fixture.connection)
        .dependency_revisions(&result.capture.source)
        .unwrap();
    assert!(captures
        .iter()
        .all(|capture| ancestors.contains(&capture.source)));
    assert!(ancestors.iter().all(|reference| {
        reference == &result.capture.source
            || captures.iter().any(|capture| &capture.source == reference)
    }));
}

#[test]
fn md_members_publish_a_native_source_and_probe_its_filesystem() {
    let _budget = NATIVE_BUDGET.lock().unwrap();
    assert_native("mdraid/raid0-ext4", "member", "md");
}

#[test]
fn materialized_md_range_uses_its_proven_capture_with_only_physical_inputs_authorized() {
    use domain::structure::{ByteRange, CapabilityKind, TargetSelector, TargetStatus};
    use sha2::{Digest, Sha256};
    use std::io::{Read, Seek};
    let _budget = NATIVE_BUDGET.lock().unwrap();
    let fixture = catalog_fixture::Fixture::new();
    let captures = fixture::images(&fixture, "mdraid/raid0-ext4", "member", 2);
    let baseline = runtime(&fixture, captures.clone(), "range-baseline");
    let derived = baseline
        .native_results
        .values()
        .find_map(|result| match result {
            NativeActivityResult::Derived(result) => Some(result.clone()),
            _ => None,
        })
        .unwrap();
    drop(baseline);
    let mut request = fixture.request(captures);
    request.goals.insert(StructureGoal::RangeRead);
    let scope = source_scope_id(&request).unwrap();
    let range_seed = structure_runtime::structure_runtime::registered_source_seed(
        &fixture.connection,
        &derived.capture,
        &scope,
    )
    .unwrap();
    let range = ByteRange::new(4096, 32).unwrap();
    request.targets = vec![TargetSelector::Block {
        view_id: range_seed.capability.view_id,
        range,
    }];
    assert!(!request.source_scope.contains(&derived.capture));
    let seeds = request
        .source_scope
        .iter()
        .map(|capture| native_source_seed(&fixture.connection, capture, &scope).unwrap())
        .collect();
    let mut registry = structure_runtime::structure_runtime::registered_registry().unwrap();
    register_native_discovery(&mut registry).unwrap();
    let report = run_request(&fixture, &request, &registry, seeds, "proven-derived-range");
    assert_eq!(report.failed_activity_count, 0);
    let target = report
        .target_results
        .iter()
        .find(|result| result.target_id == request.targets[0].identity().unwrap())
        .unwrap();
    assert_eq!(target.status, TargetStatus::Verified);
    assert!(target
        .required_capabilities
        .contains(&CapabilityKind::BlockRange));
    let receipt_id = target.evidence_ids.first().unwrap();
    let owner = persistence_sqlite::repositories::structure_run_repo::StructureRunRepo::new(
        &fixture.connection,
    )
    .find_owner_by_activity_run_id(&fixture.case_id.0, &report.run_id)
    .unwrap()
    .unwrap();
    let persistence_sqlite::repositories::structure_receipt_repo::StoredStructureReceipt::Range(
        receipt,
    ) = persistence_sqlite::repositories::structure_receipt_repo::StructureReceiptRepo::new(
        &fixture.connection,
    )
    .get_for_run(&owner, receipt_id)
    .unwrap()
    .unwrap()
    else {
        panic!("range receipt required")
    };
    let source =
        persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(&fixture.connection)
            .find_by_case(&fixture.case_id)
            .unwrap()
            .into_iter()
            .find(|source| source.id.0 == derived.capture.source.source_id)
            .unwrap();
    let mut reader = evidence_access::source_runtime::open_factory_with_cancel(
        &source.source_path,
        &source.kind,
        &fixture.cancel,
    )
    .unwrap()
    .open_reader()
    .unwrap();
    reader
        .seek(std::io::SeekFrom::Start(range.start()))
        .unwrap();
    let mut bytes = vec![0; range.length() as usize];
    reader.read_exact(&mut bytes).unwrap();
    assert_eq!(receipt.source_revision, derived.capture.source);
    assert_eq!(receipt.ranges.ranges(), &[range]);
    assert_eq!(receipt.output_sha256, hex::encode(Sha256::digest(bytes)));
}

#[test]
fn revoking_the_second_md_input_during_collection_commit_prevents_its_new_receipt() {
    use domain::structure::{ActivityState, ConflictReason, RunKey, TargetFailure};
    use persistence_sqlite::repositories::structure_run_repo::StructureRunRepo;
    use rusqlite::functions::FunctionFlags;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    let _budget = NATIVE_BUDGET.lock().unwrap();
    let fixture = catalog_fixture::Fixture::new();
    let captures = fixture::images(&fixture, "mdraid/raid0-ext4", "member", 2);
    let baseline = runtime(&fixture, captures.clone(), "collection-baseline");
    let key = baseline
        .native_results
        .iter()
        .find_map(|(key, result)| match result {
            NativeActivityResult::Observation(result)
                if result.kind == NativeObservationKind::Collection =>
            {
                Some(key.clone())
            }
            _ => None,
        })
        .unwrap();
    let original = baseline
        .activities
        .iter()
        .find(|activity| activity.work_key == key)
        .unwrap()
        .clone();
    assert_eq!(original.state, ActivityState::Succeeded);
    drop(baseline);
    let case_id = captures[1].source.case_id.clone();
    let revoked_source = captures[1].source.source_id.clone();
    let collection_key = key.clone();
    let revocations = Arc::new(AtomicUsize::new(0));
    let calls = revocations.clone();
    fixture
        .connection
        .create_scalar_function(
            "revoke_collection_input",
            1,
            FunctionFlags::SQLITE_UTF8,
            move |context| {
                if context.get::<String>(0)? == collection_key {
                    calls.fetch_add(1, Ordering::AcqRel);
                    source_kernel::source_runtime::invalidate_source(&case_id, &revoked_source);
                }
                Ok(0i64)
            },
        )
        .unwrap();
    fixture
        .connection
        .execute_batch(
            "CREATE TEMP TRIGGER revoke_collection_after_terminal_cas
         AFTER UPDATE OF state ON structure_activities WHEN NEW.state='succeeded'
         BEGIN SELECT revoke_collection_input(NEW.work_key); END;",
        )
        .unwrap();
    let report = runtime(&fixture, captures, "collection-race");
    assert_eq!(revocations.load(Ordering::Acquire), 1);
    let failed = report
        .activities
        .iter()
        .find(|activity| activity.work_key == key)
        .unwrap();
    assert_eq!(failed.state, ActivityState::Failed);
    assert_eq!(
        failed.failure,
        Some(TargetFailure::Conflicted {
            reason: ConflictReason::InputChanged
        })
    );
    assert!(failed.output_receipt.is_none());
    assert!(!report.native_results.contains_key(&key));
    let observer = persistence_sqlite::open_existing(&fixture.root.path().join("app.db")).unwrap();
    let repository = StructureRunRepo::new(&observer);
    assert!(repository
        .get_checkpoint(
            &RunKey {
                case_id: fixture.case_id.0.clone(),
                run_id: "collection-race".into()
            },
            &failed.attempt_id,
            &key,
            original.output_receipt.as_deref().unwrap(),
        )
        .unwrap()
        .is_none());
    let previous = repository
        .get_activity(
            &RunKey {
                case_id: fixture.case_id.0.clone(),
                run_id: "collection-baseline".into(),
            },
            &original.attempt_id,
            &key,
        )
        .unwrap()
        .unwrap();
    assert_eq!(previous.registration.activity, original);
    assert!(fixture.connection.is_autocommit());
}

#[test]
fn cross_image_lvm_reuses_native_group_mapping_and_publication() {
    let _budget = NATIVE_BUDGET.lock().unwrap();
    assert_native("lvm-native/shared-ext4", "pv", "lvm");
}

#[test]
fn btrfs_members_publish_an_independent_readable_namespace() {
    let _budget = NATIVE_BUDGET.lock().unwrap();
    assert_native("btrfs-pool/raid1", "member", "btrfs");
}

fn mapped_fixture(
    profile: &str,
    prefix: &str,
    name: &str,
) -> (
    catalog_fixture::Fixture,
    evidence_access::source_runtime::collection_input::MappedCollectionInput,
) {
    use evidence_access::source_runtime::collection_input::CollectionInput;

    let fixture = catalog_fixture::Fixture::new();
    let captures = fixture::images(&fixture, profile, prefix, 2);
    let report = runtime(&fixture, captures, name);
    let mapped = report
        .native_results
        .into_values()
        .filter_map(|native| match native {
            NativeActivityResult::Observation(result)
                if result.kind == NativeObservationKind::Probe =>
            {
                let input: CollectionInput =
                    serde_json::from_value(result.probe["collectionInput"].clone()).unwrap();
                match input {
                    CollectionInput::MappedVersion(input) => Some(*input),
                    CollectionInput::PhysicalManifest(_) => None,
                }
            }
            _ => None,
        })
        .next()
        .expect("real native mapped probe");
    mapped
        .validate_stored(&fixture.connection, fixture.root.path())
        .unwrap();
    (fixture, mapped)
}

fn replace_physical_parent(
    fixture: &catalog_fixture::Fixture,
    parent: &domain::structure::SourceRevisionRef,
) -> domain::structure::SourceRevisionRef {
    use std::io::{Read, Seek, SeekFrom, Write};

    use evidence_access::source_runtime::content;
    use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;

    let sources = DataSourceRepo::new(&fixture.connection);
    let id = domain::DataSourceId(parent.source_id.clone());
    let path = std::path::PathBuf::from(sources.source_path(&id).unwrap());
    let kind = sources.source_kind(&id).unwrap();
    let revisions = SourceRevisionRepo::new(&fixture.connection);
    let (_, previous) = revisions
        .current(&parent.case_id, &parent.source_id)
        .unwrap();
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    file.seek(SeekFrom::Start(32768)).unwrap();
    let mut byte = [0];
    file.read_exact(&mut byte).unwrap();
    file.seek(SeekFrom::Start(32768)).unwrap();
    file.write_all(&[byte[0] ^ 0x80]).unwrap();
    file.sync_all().unwrap();
    drop(file);
    let actual = content::capture(&path, &kind, &fixture.cancel).unwrap();
    assert_ne!(Some(actual.metadata_identity()), previous.metadata_identity);
    let replacement = revisions
        .bind(
            &parent.case_id,
            &parent.source_id,
            &domain::structure::SourceRevisionContent::observed(
                previous.acquisition_id.clone(),
                actual.logical_size,
                Some(actual.metadata_identity()),
            ),
            true,
        )
        .unwrap();
    let control = persistence_source::control::open_registered_source_db(
        &fixture.connection,
        fixture.root.path(),
        &id,
    )
    .unwrap();
    content::persist_registered_content(&control, &replacement, &actual).unwrap();
    assert_eq!(revisions.find_revision(parent).unwrap(), Some(previous));
    assert!(replacement.revision > parent.revision);
    replacement
}

#[test]
fn replacing_a_real_probe_source_retains_the_exact_target_conflict() {
    let _budget = NATIVE_BUDGET.lock().unwrap();
    let fixture = catalog_fixture::Fixture::new();
    let path = fixture.root.path().join("unrecognized.raw");
    std::fs::write(&path, [0x5au8; 64 * 1024]).unwrap();
    let capture = fixture::freeze(&fixture, &path, StructureBootstrapSourceKind::RawFile);
    let request = fixture.request(vec![capture.clone()]);
    let mut registry = ExecutableRegistry::new(16).unwrap();
    register_native_discovery(&mut registry).unwrap();
    structure_runtime::structure_runtime::native_catalog::register_native_catalog(
        &mut registry,
        vec![],
        None,
        None,
    )
    .unwrap();
    let seed = native_source_seed(
        &fixture.connection,
        &capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    let report = run_request(&fixture, &request, &registry, vec![seed], "replaced-probe");
    assert_eq!(report.native_results.len(), 1);
    assert_eq!(report.activities.len(), 1);
    assert_eq!(
        report.activities[0].state,
        domain::structure::ActivityState::Succeeded
    );
    assert!(report.target_results.is_empty());
    assert!(
        persistence_sqlite::repositories::catalog_publication_repo::CatalogPublicationRepo::new(
            &fixture.connection,
        )
        .find(&domain::DataSourceId(capture.source.source_id.clone()))
        .unwrap()
        .is_none()
    );
    assert_eq!(std::fs::read(&path).unwrap(), [0x5au8; 64 * 1024]);
    let observation = report
        .native_results
        .values()
        .find_map(|result| match result {
            NativeActivityResult::Observation(observation)
                if observation.kind == NativeObservationKind::Probe =>
            {
                Some(observation)
            }
            _ => None,
        })
        .unwrap();
    assert!(observation.plans.is_empty());
    assert_eq!(observation.probe["catalogCandidate"], false);
    let replacement = replace_physical_parent(&fixture, &capture.source);
    assert!(replacement.revision > capture.source.revision);
    assert!(matches!(
        observation.validate_stored(&fixture.connection, fixture.root.path(), &fixture.cancel),
        Err(structure_runtime::structure_runtime::RuntimeError::Target(
            domain::structure::TargetFailure::Conflicted {
                reason: domain::structure::ConflictReason::InputChanged,
            }
        ))
    ));
}

#[test]
fn an_unobserved_collection_member_preserves_an_independent_target() {
    use domain::structure::{
        ByteRange, CapabilityKind, RunKey, TargetFailure, TargetSelector, TargetStatus,
    };
    use persistence_sqlite::repositories::structure_run_repo::StructureRunRepo;
    use structure_runtime::structure_runtime::{
        frontier::CapabilityEntry, native_discovery::STORAGE_MEMBER_ROLE, registered_registry,
        registered_source_seed,
    };

    let _budget = NATIVE_BUDGET.lock().unwrap();
    let fixture = catalog_fixture::Fixture::new();
    let mut captures = fixture::images(&fixture, "mdraid/raid0-ext4", "member", 2);
    let path = fixture.root.path().join("independent.raw");
    std::fs::write(&path, [0x5au8; 64 * 1024]).unwrap();
    captures.push(fixture::freeze(
        &fixture,
        &path,
        StructureBootstrapSourceKind::RawFile,
    ));
    let mut request = fixture.request(captures.clone());
    request.adapter_hints.insert("native-probe-physical".into());
    let scope = source_scope_id(&request).unwrap();
    let physical = captures
        .iter()
        .map(|capture| native_source_seed(&fixture.connection, capture, &scope).unwrap())
        .collect::<Vec<_>>();
    let mut registry = registered_registry().unwrap();
    register_native_discovery(&mut registry).unwrap();
    let probes = run_request(
        &fixture,
        &request,
        &registry,
        physical.clone(),
        "binding-probes",
    );
    assert_eq!(probes.activities.len(), captures.len());
    assert!(
        probes.activities.iter().all(|activity| {
            activity.state == domain::structure::ActivityState::Succeeded
                && activity.output_receipt.is_some()
        }),
        "initial probe activities: {:#?}\nunavailable activities: {:#?}\nsource captures: {:#?}",
        probes.activities,
        probes.unavailable_activities,
        captures,
    );
    let repository = StructureRunRepo::new(&fixture.connection);
    let first_probe = probes
        .activities
        .iter()
        .find(|activity| {
            probes
                .native_results
                .get(&activity.work_key)
                .is_some_and(|result| result.source_capture() == &captures[0])
        })
        .unwrap();
    let checkpoint = repository
        .get_checkpoint(
            &RunKey {
                case_id: request.case_id.clone(),
                run_id: "binding-probes".into(),
            },
            &first_probe.attempt_id,
            &first_probe.work_key,
            first_probe.output_receipt.as_deref().unwrap(),
        )
        .unwrap()
        .unwrap();
    let published: Vec<CapabilityEntry> =
        serde_json::from_value(checkpoint.payload["capabilities"].clone()).unwrap();
    let member = published
        .into_iter()
        .find(|entry| entry.native_roles.contains(STORAGE_MEMBER_ROLE))
        .unwrap();
    replace_physical_parent(&fixture, &captures[1].source);
    request.adapter_hints = ["native-collection".into(), "registered-source".into()]
        .into_iter()
        .collect();
    let independent = registered_source_seed(&fixture.connection, &captures[2], &scope).unwrap();
    request.targets = vec![
        TargetSelector::Block {
            view_id: member.capability.view_id.clone(),
            range: ByteRange::new(0, 16).unwrap(),
        },
        TargetSelector::Block {
            view_id: independent.capability.view_id.clone(),
            range: ByteRange::new(0, 16).unwrap(),
        },
    ];
    let report = run_request(
        &fixture,
        &request,
        &registry,
        vec![member, physical[1].clone(), independent],
        "binding-isolation",
    );
    let result = |index: usize| {
        report
            .target_results
            .iter()
            .find(|result| result.target_id == request.targets[index].identity().unwrap())
            .unwrap()
    };
    assert_eq!(result(0).status, TargetStatus::NeedsEvidence);
    assert_eq!(
        result(0).error,
        Some(TargetFailure::MissingCapabilities {
            capabilities: [CapabilityKind::BlockRange].into_iter().collect(),
        })
    );
    assert!(result(0).evidence_ids.is_empty());
    assert_eq!(result(1).status, TargetStatus::Verified);
    assert!(result(1).error.is_none());
    assert!(!result(1).evidence_ids.is_empty());
    assert!(!report.goals_complete());
    assert!(report.has_verified_goals());
    assert_eq!(report.activities.len(), 2);
    assert!(report.activities.iter().all(|activity| {
        activity.state == domain::structure::ActivityState::Succeeded
            && activity.output_receipt.is_some()
    }));
    assert_eq!(
        repository
            .get_checkpoint(
                &RunKey {
                    case_id: request.case_id.clone(),
                    run_id: "binding-probes".into()
                },
                &first_probe.attempt_id,
                &first_probe.work_key,
                first_probe.output_receipt.as_deref().unwrap(),
            )
            .unwrap(),
        Some(checkpoint)
    );
}

#[test]
fn a_failed_real_collection_blocks_both_consumers_and_preserves_independent_bytes() {
    use domain::structure::{
        ActivityState, ByteRange, ConflictReason, TargetFailure, TargetSelector, TargetStatus,
    };
    use rusqlite::functions::FunctionFlags;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    let _budget = NATIVE_BUDGET.lock().unwrap();
    let fixture = catalog_fixture::Fixture::new();
    let mut captures = fixture::images(&fixture, "mdraid/raid0-ext4", "member", 2);
    let baseline = runtime(&fixture, captures.clone(), "consumer-baseline");
    let derived = baseline
        .native_results
        .values()
        .find_map(|result| match result {
            NativeActivityResult::Derived(result) => Some(result.capture.clone()),
            _ => None,
        })
        .unwrap();
    let old_receipts = baseline
        .activities
        .iter()
        .map(|activity| activity.output_receipt.clone())
        .collect::<Vec<_>>();
    assert!(old_receipts.iter().all(Option::is_some));
    drop(baseline);
    let independent_path = fixture.root.path().join("independent-consumer.raw");
    let bytes = b"independent source bytes";
    std::fs::write(&independent_path, bytes).unwrap();
    captures.push(fixture::freeze(
        &fixture,
        &independent_path,
        StructureBootstrapSourceKind::RawFile,
    ));
    let mut request = fixture.request(captures.clone());
    request.goals.insert(StructureGoal::RangeRead);
    let scope = source_scope_id(&request).unwrap();
    let view = canonical_identity("native-source-view-v1", &derived).unwrap();
    let independent = structure_runtime::structure_runtime::registered_source_seed(
        &fixture.connection,
        &captures[2],
        &scope,
    )
    .unwrap();
    request.targets = vec![
        TargetSelector::Block {
            view_id: view.clone(),
            range: ByteRange::new(0, 16).unwrap(),
        },
        TargetSelector::Block {
            view_id: view,
            range: ByteRange::new(512, 16).unwrap(),
        },
        TargetSelector::Block {
            view_id: independent.capability.view_id.clone(),
            range: ByteRange::new(0, bytes.len() as u64).unwrap(),
        },
    ];
    let revocations = Arc::new(AtomicUsize::new(0));
    let calls = revocations.clone();
    let case = fixture.case_id.0.clone();
    let parent = captures[1].source.source_id.clone();
    fixture
        .connection
        .create_scalar_function(
            "revoke_collection_consumer",
            0,
            FunctionFlags::SQLITE_UTF8,
            move |_| {
                calls.fetch_add(1, Ordering::AcqRel);
                source_kernel::source_runtime::invalidate_source(&case, &parent);
                Ok(0i64)
            },
        )
        .unwrap();
    fixture
        .connection
        .execute_batch(
            "CREATE TEMP TRIGGER revoke_before_collection_execute
        AFTER UPDATE OF state ON structure_activities
        WHEN NEW.state='running' AND EXISTS(
            SELECT 1 FROM structure_run_activity_definitions WHERE work_key=NEW.work_key
            AND json_extract(definition_json,'$.work.operationId')='bind-native-members')
        BEGIN SELECT revoke_collection_consumer(); END;",
        )
        .unwrap();
    let mut registry = structure_runtime::structure_runtime::registered_registry().unwrap();
    register_native_discovery(&mut registry).unwrap();
    let seeds = captures[..2]
        .iter()
        .map(|capture| native_source_seed(&fixture.connection, capture, &scope).unwrap())
        .chain(std::iter::once(independent))
        .collect();
    let report = run_request(&fixture, &request, &registry, seeds, "consumer-isolation");
    assert_eq!(revocations.load(Ordering::Acquire), 1);
    for target in &request.targets[..2] {
        let result = report
            .target_results
            .iter()
            .find(|result| result.target_id == target.identity().unwrap())
            .unwrap();
        assert_eq!(result.status, TargetStatus::Conflicted);
        assert_eq!(
            result.error,
            Some(TargetFailure::Conflicted {
                reason: ConflictReason::InputChanged
            })
        );
        assert!(result.evidence_ids.is_empty());
    }
    let result = report
        .target_results
        .iter()
        .find(|result| result.target_id == request.targets[2].identity().unwrap())
        .unwrap();
    assert_eq!(result.status, TargetStatus::Verified);
    let receipt =
        persistence_sqlite::repositories::structure_receipt_repo::StructureReceiptRepo::new(
            &fixture.connection,
        )
        .get_native(
            &fixture.case_id.0,
            result.evidence_ids.iter().next().unwrap(),
        )
        .unwrap()
        .unwrap();
    let persistence_sqlite::repositories::structure_receipt_repo::StoredStructureReceipt::Range(
        receipt,
    ) = receipt
    else {
        panic!("actual range receipt");
    };
    assert_eq!(receipt.bytes_verified, bytes.len() as u64);
    assert_eq!(
        receipt.output_sha256,
        infrastructure::hashing::sha256_bytes(bytes)
    );
    assert!(report
        .activities
        .iter()
        .any(|activity| activity.state == ActivityState::Failed
            && activity.failure
                == Some(TargetFailure::Conflicted {
                    reason: ConflictReason::InputChanged
                })));
    assert!(!report
        .native_results
        .values()
        .any(|result| matches!(result, NativeActivityResult::Derived(_))));
}

fn run_request(
    fixture: &catalog_fixture::Fixture,
    request: &domain::structure::StructureRequest,
    registry: &ExecutableRegistry,
    seeds: Vec<frontier::CapabilityEntry>,
    name: &str,
) -> structure_runtime::structure_runtime::RuntimeReport {
    let owner = fixture.running(request, name);
    run(
        RuntimeStart {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            request,
            registry,
            owner: &owner,
            submission: &domain::structure::StructureSubmission::from_registered(request).unwrap(),
            cancel: &fixture.cancel,
        },
        seeds,
        vec![],
    )
    .unwrap()
}

#[test]
fn final_unrelated_probe_wakes_an_incomplete_native_member_group() {
    use domain::structure::{CapabilityKind, RunKey};
    use persistence_sqlite::repositories::structure_run_repo::StructureRunRepo;
    use structure_runtime::structure_runtime::{
        frontier::CapabilityEntry, native_discovery::STORAGE_MEMBER_ROLE, ActivityDefinition,
    };

    let _budget = NATIVE_BUDGET.lock().unwrap();
    let fixture = catalog_fixture::Fixture::new();
    let path = fixture::image(&fixture, "mdraid/raid0-ext4/member-0.raw.gz", "member.raw");
    let member = fixture::freeze(&fixture, &path, StructureBootstrapSourceKind::RawFile);
    let path = fixture.root.path().join("unrelated.raw");
    std::fs::write(&path, [0x5au8; 64 * 1024]).unwrap();
    let unrelated = fixture::freeze(&fixture, &path, StructureBootstrapSourceKind::RawFile);
    let request = fixture.request(vec![member.clone(), unrelated.clone()]);
    let scope = source_scope_id(&request).unwrap();
    let seeds = request
        .source_scope
        .iter()
        .map(|capture| native_source_seed(&fixture.connection, capture, &scope).unwrap())
        .collect();
    let mut registry = ExecutableRegistry::new(8).unwrap();
    register_native_discovery(&mut registry).unwrap();
    let report = run_request(&fixture, &request, &registry, seeds, "final-probe");
    let repository = StructureRunRepo::new(&fixture.connection);
    let published = |capture: &domain::structure::SourceCaptureRef| {
        let activity = report
            .activities
            .iter()
            .find(|activity| {
                matches!(report.native_results.get(&activity.work_key),
                Some(NativeActivityResult::Observation(value))
                    if value.kind == NativeObservationKind::Probe && &value.capture == capture)
            })
            .unwrap();
        let checkpoint = repository
            .get_checkpoint(
                &RunKey {
                    case_id: request.case_id.clone(),
                    run_id: "final-probe".into(),
                },
                &activity.attempt_id,
                &activity.work_key,
                activity.output_receipt.as_deref().unwrap(),
            )
            .unwrap()
            .unwrap();
        serde_json::from_value::<Vec<CapabilityEntry>>(checkpoint.payload["capabilities"].clone())
            .unwrap()
            .into_iter()
            .find(|entry| entry.capability.kind == CapabilityKind::MemberMetadata)
            .unwrap()
    };
    let first = published(&member);
    let last = published(&unrelated);
    let unprobed = native_source_seed(&fixture.connection, &unrelated, &scope).unwrap();
    assert!(first.native_roles.contains(STORAGE_MEMBER_ROLE));
    assert!(!last.native_roles.contains(STORAGE_MEMBER_ROLE));
    let mut index = CapabilityIndex::new(8).unwrap();
    index.publish(first.clone()).unwrap();
    index.publish(unprobed.clone()).unwrap();
    let admitted = request
        .source_scope
        .iter()
        .map(|capture| {
            (
                canonical_identity("source-capture-v1", capture).unwrap(),
                capture.clone(),
            )
        })
        .collect();
    let bind = |index: &CapabilityIndex, changed: &CapabilityEntry| {
        registry
            .get("native-collection", "bind-native-members")
            .unwrap()
            .bind(&BindingContext {
                request: &request,
                changed,
                capabilities: index,
                admitted_captures: &admitted,
                source_queries: None,
            })
            .unwrap()
    };
    assert!(
        matches!(bind(&index, &first), BindingDecision::Bound(definitions) if definitions.is_empty())
    );
    index.publish(last.clone()).unwrap();
    assert!(registry
        .matching(&last)
        .iter()
        .any(|operation| { operation.descriptor().adapter_id == "native-collection" }));
    let BindingDecision::Bound(definitions) = bind(&index, &last) else {
        panic!("the final actual probe must revisit the native group");
    };
    assert_eq!(definitions.len(), 1);
    assert_eq!(definitions[0].subject.source(), Some(&member));
    let stored = report
        .activities
        .iter()
        .find_map(|activity| {
            let stored = repository
                .get_activity(
                    &RunKey {
                        case_id: request.case_id.clone(),
                        run_id: "final-probe".into(),
                    },
                    &activity.attempt_id,
                    &activity.work_key,
                )
                .unwrap()
                .unwrap();
            let definition: ActivityDefinition =
                serde_json::from_value(stored.registration.definition).unwrap();
            (definition.work.operation_id == "bind-native-members").then_some(activity)
        })
        .unwrap();
    assert_eq!(stored.state, domain::structure::ActivityState::Blocked);
    assert_eq!(
        stored.failure,
        Some(domain::structure::TargetFailure::MissingEvidence {
            requirement: domain::structure::EvidenceRequirement::ReferencedContent,
        })
    );
    drop(report);
    fixture.connection.close().unwrap();
    let mut isolated = CapabilityIndex::with_limits(8, 32).unwrap();
    isolated.publish(first.clone()).unwrap();
    isolated.publish(unprobed).unwrap();
    assert!(matches!(bind(&isolated, &first), BindingDecision::Bound(items) if items.is_empty()));
    isolated.publish(last.clone()).unwrap();
    let BindingDecision::Bound(rebound) = bind(&isolated, &last) else {
        panic!("binding uses only the recorded collection facts");
    };
    assert_eq!(rebound, definitions);
}

#[test]
fn mapped_inputs_reject_a_new_physical_parent_revision() {
    use evidence_access::{
        datasource_service::{CollectionPlanError, FrozenCollectionSource},
        source_runtime::{collection_input::CollectionInput, content::ContentError},
    };
    use persistence_sqlite::{repositories::storage_object_repo::StorageObjectRepo, DbError};

    let _budget = NATIVE_BUDGET.lock().unwrap();
    for (profile, prefix, name) in [
        ("mdraid/raid0-ext4", "member", "md-parent-replacement"),
        ("lvm-native/shared-ext4", "pv", "lv-parent-replacement"),
    ] {
        let (fixture, mapped) = mapped_fixture(profile, prefix, name);
        let identity = CollectionInput::MappedVersion(Box::new(mapped.clone()));
        let digest = identity.identity_sha256().unwrap();
        let parent = mapped.version.parent_source_revisions[0].clone();
        let replacement = replace_physical_parent(&fixture, &parent);
        assert!(matches!(
            SourceRevisionRepo::new(&fixture.connection).require_current(&replacement),
            Ok(())
        ));
        let error = mapped
            .validate_stored(&fixture.connection, fixture.root.path())
            .unwrap_err();
        let ContentError::Io(error) = error else {
            panic!("expected actual ancestor revision conflict: {error:?}");
        };
        assert!(matches!(
            error
                .get_ref()
                .and_then(|error| error.downcast_ref::<DbError>()),
            Some(DbError::SourceRevisionChanged)
        ));
        let error = FrozenCollectionSource::restore_derived(
            &fixture.connection,
            fixture.root.path(),
            &mapped.capture,
            &digest,
            &fixture.cancel,
        )
        .err()
        .expect("stale mapped input must not restore");
        let CollectionPlanError::Io(error) = error else {
            panic!("expected actual ancestor revision conflict: {error:?}");
        };
        assert!(matches!(
            error
                .get_ref()
                .and_then(|error| error.downcast_ref::<DbError>()),
            Some(DbError::SourceRevisionChanged)
        ));
        assert_eq!(
            StorageObjectRepo::new(&fixture.connection)
                .version_for_source(
                    &mapped.capture.source.case_id,
                    &mapped.capture.source.source_id
                )
                .unwrap(),
            Some(mapped.version)
        );
    }
}

fn change_native_descriptor(
    mapped: &evidence_access::source_runtime::collection_input::MappedCollectionInput,
) {
    use evidence_access::source_runtime::collection_input::NativeCollectionMapping;

    let mut mapping = mapped.mapping.clone();
    let bytes = match &mut mapping {
        NativeCollectionMapping::Md(plan) => {
            let evidence_access::mdraid::MdRaidMemberOrigin::Direct { byte_offset, .. } =
                &mut plan.members[0].origin
            else {
                panic!("real direct MD fixture member");
            };
            *byte_offset += 512;
            serde_json::to_vec_pretty(plan).unwrap()
        }
        NativeCollectionMapping::Lvm(plan) => {
            plan.sources[0].offset += 512;
            serde_json::to_vec_pretty(plan).unwrap()
        }
    };
    let original = std::fs::read(&mapped.source_path).unwrap();
    assert_ne!(bytes, original);
    std::fs::write(&mapped.source_path, bytes).unwrap();
}

#[test]
fn mapped_inputs_reject_changed_native_descriptors() {
    use evidence_access::{
        datasource_service::{CollectionPlanError, FrozenCollectionSource},
        source_runtime::{collection_input::CollectionInput, content::ContentError},
    };

    let _budget = NATIVE_BUDGET.lock().unwrap();
    for (profile, prefix, name) in [
        ("mdraid/raid0-ext4", "member", "md-mapping-replacement"),
        ("lvm-native/shared-ext4", "pv", "lv-mapping-replacement"),
    ] {
        let (fixture, mapped) = mapped_fixture(profile, prefix, name);
        let digest = CollectionInput::MappedVersion(Box::new(mapped.clone()))
            .identity_sha256()
            .unwrap();
        let mut incomplete = mapped.clone();
        incomplete
            .dependency_revisions
            .retain(|reference| *reference == mapped.capture.source);
        assert!(matches!(
            incomplete.validate(),
            Err(ContentError::InvalidIdentity)
        ));
        change_native_descriptor(&mapped);
        SourceRevisionRepo::new(&fixture.connection)
            .require_current(&mapped.capture.source)
            .unwrap();
        let error = mapped
            .validate_stored(&fixture.connection, fixture.root.path())
            .unwrap_err();
        let ContentError::Io(error) = error else {
            panic!("expected native descriptor identity rejection: {error:?}");
        };
        assert_native_descriptor_error(&error, &mapped.source_kind);
        let error = FrozenCollectionSource::restore_derived(
            &fixture.connection,
            fixture.root.path(),
            &mapped.capture,
            &digest,
            &fixture.cancel,
        )
        .err()
        .expect("changed native mapping must not restore");
        let CollectionPlanError::Io(error) = error else {
            panic!("expected native descriptor identity rejection: {error:?}");
        };
        assert_native_descriptor_error(&error, &mapped.source_kind);
    }
}

fn assert_native_descriptor_error(error: &std::io::Error, kind: &domain::DataSourceKind) {
    match kind {
        domain::DataSourceKind::MdRaid => assert!(matches!(
            error
                .get_ref()
                .and_then(|error| error.downcast_ref::<evidence_access::mdraid::MdRaidPlanError>()),
            Some(evidence_access::mdraid::MdRaidPlanError::InvalidContentIdentity)
        )),
        domain::DataSourceKind::LvmLogicalVolume => assert!(matches!(
            error
                .get_ref()
                .and_then(|error| error.downcast_ref::<evidence_access::lvm::LvmPlanError>()),
            Some(evidence_access::lvm::LvmPlanError::InvalidContentIdentity)
        )),
        _ => panic!("real mapped MD/LVM fixture"),
    }
}
#[path = "../support/runtime_report_test_ext.rs"]
pub mod runtime_report_test_ext;
use runtime_report_test_ext::RuntimeReportTestExt;
