use crate::{catalog_fixture, discovery_fixture as fixture};

use std::{
    collections::BTreeSet,
    sync::{Mutex, Once},
};

use domain::structure::{
    ActivityState, EvidenceRequirement, RunKey, SourceCaptureRef, StructureBootstrapSourceKind,
    StructureSubmission, TargetFailure,
};
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::LinuxImportSetMemberRecord;
use persistence_sqlite::repositories::LinuxImportSetRecord;
use persistence_sqlite::repositories::LinuxImportSetRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use structure_runtime::structure_runtime::native_source_seed;
use structure_runtime::structure_runtime::register_native_discovery;
use structure_runtime::structure_runtime::run;
use structure_runtime::structure_runtime::source_scope_id;
use structure_runtime::structure_runtime::ActivityDefinition;
use structure_runtime::structure_runtime::NativeActivityResult;
use structure_runtime::structure_runtime::NativeInputBinding;
use structure_runtime::structure_runtime::NativeObservationKind;
use structure_runtime::structure_runtime::NativeStoragePlan;
use structure_runtime::structure_runtime::RuntimeReport;
use structure_runtime::structure_runtime::RuntimeStart;

static NATIVE_BUDGET: Mutex<()> = Mutex::new(());
static TEST_LOGGING: Once = Once::new();

fn clone_images(
    fixture: &mut catalog_fixture::Fixture,
    originals: &[SourceCaptureRef],
) -> Vec<SourceCaptureRef> {
    originals
        .iter()
        .enumerate()
        .map(|(index, capture)| {
            let original = DataSourceRepo::new(&fixture.connection)
                .source_path(&domain::DataSourceId(capture.source.source_id.clone()))
                .unwrap();
            let path = fixture.root.path().join(format!("cloned-{index}.raw"));
            std::fs::copy(original, &path).unwrap();
            fixture::freeze(fixture, &path, StructureBootstrapSourceKind::RawFile)
        })
        .collect()
}

fn register_collection(
    fixture: &catalog_fixture::Fixture,
    id: &str,
    captures: &[SourceCaptureRef],
) {
    let sets = LinuxImportSetRepo::new(&fixture.connection);
    sets.insert(&LinuxImportSetRecord {
        id: id.into(),
        case_id: fixture.case_id.0.clone(),
        name: id.into(),
        root_path: fixture.root.path().to_string_lossy().into(),
        import_state: "importing".into(),
        member_count: captures.len() as u32,
        ready_count: 0,
        failed_count: 0,
        last_error: None,
    })
    .unwrap();
    for (index, capture) in captures.iter().enumerate() {
        sets.insert_member(&LinuxImportSetMemberRecord {
            import_set_id: id.into(),
            member_index: index as u32,
            source_path: DataSourceRepo::new(&fixture.connection)
                .source_path(&domain::DataSourceId(capture.source.source_id.clone()))
                .unwrap(),
            source_kind: "raw".into(),
            data_source_id: Some(capture.source.source_id.clone()),
            import_state: "pending".into(),
            last_error: None,
        })
        .unwrap();
    }
}

fn discover(
    fixture: &mut catalog_fixture::Fixture,
    captures: Vec<SourceCaptureRef>,
) -> RuntimeReport {
    TEST_LOGGING.call_once(|| {
        let _ = tracing::subscriber::set_global_default(
            tracing_subscriber::fmt()
                .with_ansi(false)
                .with_test_writer()
                .with_max_level(tracing::Level::INFO)
                .finish(),
        );
    });
    let request = fixture.request(captures);
    let owner = fixture.running(&request, "collection-scope");
    let scope = source_scope_id(&request).unwrap();
    let seeds = request
        .source_scope
        .iter()
        .map(|capture| native_source_seed(&fixture.connection, capture, &scope).unwrap())
        .collect();
    let mut registry = structure_runtime::structure_runtime::ExecutableRegistry::new(8).unwrap();
    register_native_discovery(&mut registry).unwrap();
    run(
        RuntimeStart {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            registry: &registry,
            owner: &owner,
            submission: &StructureSubmission::from_registered(&request).unwrap(),
            cancel: &fixture.cancel,
        },
        seeds,
        vec![],
    )
    .unwrap()
}

fn assert_missing_member_activities(
    fixture: &catalog_fixture::Fixture,
    report: &RuntimeReport,
    captures: &[SourceCaptureRef],
) {
    let repository = StructureRunRepo::new(&fixture.connection);
    let key = RunKey {
        case_id: fixture.case_id.0.clone(),
        run_id: "collection-scope".into(),
    };
    let mut missing = Vec::new();
    for activity in &report.activities {
        let stored = repository
            .get_activity(&key, &activity.attempt_id, &activity.work_key)
            .unwrap()
            .unwrap();
        let definition: ActivityDefinition =
            serde_json::from_value(stored.registration.definition).unwrap();
        if definition.work.operation_id != "bind-native-members" {
            continue;
        }
        let inputs: Vec<NativeInputBinding> =
            serde_json::from_value(definition.parameters["inputs"].clone()).unwrap();
        assert_eq!(inputs.len(), 1);
        assert_eq!(activity.state, ActivityState::Blocked);
        assert_eq!(
            activity.failure,
            Some(TargetFailure::MissingEvidence {
                requirement: EvidenceRequirement::ReferencedContent,
            })
        );
        missing.push(inputs[0].capture.clone());
    }
    assert_eq!(missing.len(), captures.len(), "{:?}", report.activities);
    for capture in captures {
        assert_eq!(
            missing
                .iter()
                .filter(|observed| *observed == capture)
                .count(),
            1
        );
    }
}

#[test]
fn selected_members_across_batches_complete_md_lvm_and_btrfs() {
    let _budget = NATIVE_BUDGET.lock().unwrap();
    for (profile, prefix) in [
        ("mdraid/raid0-ext4", "member"),
        ("lvm-native/shared-ext4", "pv"),
        ("btrfs-pool/raid1", "member"),
    ] {
        let mut fixture = catalog_fixture::Fixture::new();
        let captures = fixture::images(&mut fixture, profile, prefix, 2);
        register_collection(&fixture, "first-set", &captures[..1]);
        register_collection(&fixture, "second-set", &captures[1..]);
        let report = discover(&mut fixture, captures.clone());
        let derived = report
            .native_results
            .values()
            .find_map(|result| match result {
                NativeActivityResult::Derived(value) => Some(value),
                _ => None,
            });
        let derived = derived.unwrap_or_else(|| panic!("{profile}: {:?}", report.activities));
        assert_eq!(derived.plan.parents.len(), 2);
        assert!(derived
            .plan
            .parents
            .iter()
            .all(|input| captures.contains(&input.capture)));
        derived
            .validate_stored(&fixture.connection, fixture.root.path(), &fixture.cancel)
            .unwrap();
        let probes = report
            .native_results
            .values()
            .filter(|result| {
                matches!(result, NativeActivityResult::Observation(value)
                if value.kind == NativeObservationKind::Probe && captures.contains(&value.capture))
            })
            .count();
        assert_eq!(probes, 2, "{profile}: {:?}", report.activities);
        for result in report.native_results.values() {
            if let NativeActivityResult::Observation(result) = result {
                if result.kind == NativeObservationKind::Collection {
                    assert_eq!(result.inputs.len(), 2);
                }
            }
        }
    }
}

#[test]
fn selected_standalone_and_batched_sources_can_complete_one_array() {
    let _budget = NATIVE_BUDGET.lock().unwrap();
    let mut fixture = catalog_fixture::Fixture::new();
    let captures = fixture::images(&mut fixture, "mdraid/raid0-ext4", "member", 2);
    register_collection(&fixture, "selected-set", &captures[..1]);
    let report = discover(&mut fixture, captures);
    assert!(report
        .native_results
        .values()
        .any(|result| matches!(result, NativeActivityResult::Derived(_))));
}

#[test]
fn unselected_case_members_cannot_complete_the_selected_native_group() {
    let _budget = NATIVE_BUDGET.lock().unwrap();
    let mut fixture = catalog_fixture::Fixture::new();
    let captures = fixture::images(&mut fixture, "mdraid/raid0-ext4", "member", 2);
    register_collection(&fixture, "selected-set", &captures);
    let unselected = DataSourceRepo::new(&fixture.connection)
        .source_path(&domain::DataSourceId(captures[1].source.source_id.clone()))
        .unwrap();
    std::fs::remove_file(unselected).unwrap();
    let report = discover(&mut fixture, captures[..1].to_vec());
    assert_missing_member_activities(&fixture, &report, &captures[..1]);
    assert!(!report
        .native_results
        .values()
        .any(|result| matches!(result, NativeActivityResult::Derived(_))));
    assert!(report.native_results.values().all(|result| matches!(result,
        NativeActivityResult::Observation(value) if value.capture == captures[0])));
}

#[test]
fn cloned_native_uuids_preserve_observations_without_choosing_an_arbitrary_pair() {
    let _budget = NATIVE_BUDGET.lock().unwrap();
    let mut fixture = catalog_fixture::Fixture::new();
    let first = fixture::images(&mut fixture, "mdraid/raid0-ext4", "member", 2);
    let cloned = clone_images(&mut fixture, &first);
    register_collection(&fixture, "first-set", &first);
    register_collection(&fixture, "cloned-set", &cloned);
    let captures = first.iter().chain(&cloned).cloned().collect::<Vec<_>>();
    assert_eq!(
        captures
            .iter()
            .map(|capture| capture.acquisition_id.0.as_str())
            .collect::<BTreeSet<_>>()
            .len(),
        4
    );
    let report = discover(&mut fixture, captures);
    let derived = report
        .native_results
        .values()
        .filter_map(|result| match result {
            NativeActivityResult::Derived(value)
                if matches!(value.plan.plan, NativeStoragePlan::Md(_)) =>
            {
                Some(value)
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(derived.is_empty(), "{:?}", report.activities);
    assert!(
        report
            .activities
            .iter()
            .any(|activity| matches!(activity.failure, Some(TargetFailure::Conflicted { .. }))),
        "{:?}",
        report.activities
    );
    for (original, cloned) in first.iter().zip(&cloned) {
        let observations = |capture: &SourceCaptureRef| {
            report
                .native_results
                .values()
                .find_map(|result| match result {
                    NativeActivityResult::Observation(value)
                        if value.kind == NativeObservationKind::Probe
                            && value.capture == *capture =>
                    {
                        Some(
                            value
                                .observations
                                .iter()
                                .map(|observation| observation.native_identity.clone())
                                .collect::<BTreeSet<_>>(),
                        )
                    }
                    _ => None,
                })
                .unwrap()
        };
        let observed = observations(original);
        assert!(!observed.is_empty());
        assert_eq!(observed, observations(cloned));
    }
}
