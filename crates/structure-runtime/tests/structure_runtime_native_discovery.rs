#[path = "support/native_catalog_runtime_fixture.rs"]
mod catalog_fixture;
#[path = "support/native_catalog_runtime_input.rs"]
mod catalog_input;
#[path = "support/native_discovery_fixture.rs"]
mod fixture;

use std::{collections::BTreeMap, sync::Mutex};

use domain::structure::{canonical_identity, StructureBootstrapSourceKind, StructureGoal};
use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;
use structure_runtime::structure_runtime::{
    frontier::CapabilityIndex,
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
    let mut request = fixture.request(captures);
    request.resource_policy.bytes = 512 * 1024 * 1024;
    request.resource_policy.active_work_items = 256;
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
            run_id: &owner.activity_run_id().unwrap(),
            attempt_id: &owner.attempt_id,
            owner_id: &owner.owner_id,
            cancel: &fixture.cancel,
        },
        seeds,
        vec![],
    )
    .unwrap()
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
        let observation = report
            .native_results
            .values()
            .find_map(|result| match result {
                NativeActivityResult::Observation(result)
                    if result.kind == NativeObservationKind::Probe =>
                {
                    Some(result)
                }
                _ => None,
            })
            .unwrap();
        assert_eq!(observation.capture, capture);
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
        assert!(input.logical_sha256().is_none());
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
        let control = source_kernel::source_db::open_registered_source_db_read_only(
            &fixture.connection,
            fixture.root.path(),
            &domain::DataSourceId(result.capture.source.source_id.clone()),
        )
        .unwrap();
        assert!(persistence_source::detail::read_physical_content_binding(
            &control,
            &result.capture.source
        )
        .is_err());
    }
    let mut modified = result.clone();
    modified.parents.pop();
    assert!(modified
        .validate_stored(&fixture.connection, fixture.root.path(), &fixture.cancel)
        .is_err());
}

#[test]
fn md_members_publish_a_native_source_and_probe_its_filesystem() {
    let _budget = NATIVE_BUDGET.lock().unwrap();
    assert_native("mdraid/raid0-ext4", "member", "md");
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

    use evidence_access::source_runtime::{content, snapshot::SourceSnapshot};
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
    let snapshot = SourceSnapshot::capture_images(&[
        evidence_access::datasource_service::LvmDiscoverySource::new(&path, kind),
    ])
    .unwrap();
    assert_ne!(
        Some(actual.logical_sha256.as_str()),
        previous.logical_sha256.as_deref()
    );
    let replacement = revisions
        .bind(
            &parent.case_id,
            &parent.source_id,
            &domain::structure::SourceRevisionContent::captured(
                previous.acquisition_id.clone(),
                actual.logical_size,
                Some(snapshot.metadata_identity()),
                actual.logical_sha256.clone(),
            ),
            true,
        )
        .unwrap();
    let control = source_kernel::source_db::open_registered_source_db(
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
