#[path = "support/analysis_page_visitor.rs"]
mod analysis_page_visitor;
#[path = "support/core_runtime_fixture.rs"]
mod fixture;
#[path = "support/structure_layer_fixture.rs"]
mod layers;
#[path = "support/analysis_page_results.rs"]
mod results;
#[path = "support/structure_runtime_run.rs"]
mod runs;
use structure_runtime::structure_runtime as runtime;

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::{RunOwner, StructureGoal, StructureSubmission};
use structure_runtime::structure_runtime::{
    analysis_source_seeds, goal_requirements::register_requested_analysis,
    native_processing::NativeProcessingSettings, run, source_scope_id, ExecutableRegistry,
    LayerAnalysisProfile, RuntimeStart,
};

#[test]
fn linux_candidates_cross_activity_windows_empty_pages_and_exact_full_final_page() {
    let mut fixture = fixture::Fixture::new();
    fixture.root.disable_cleanup(true);
    let excluded = fixture.source("unselected", b"outside the requested source scope");
    let mut files = (0..30)
        .map(|index| {
            (
                format!("notes/{index}.txt"),
                b"ordinary evidence\n".to_vec(),
            )
        })
        .collect::<Vec<_>>();
    files.extend((0..33).map(|index| {
        (
            format!("root-{index}/etc/os-release"),
            format!("ID=debian\nVERSION_ID=\"{index}\"\n").into_bytes(),
        )
    }));
    let borrowed = files
        .iter()
        .map(|(path, bytes)| (path.as_str(), bytes.as_slice()))
        .collect::<Vec<_>>();
    let capture =
        layers::logical_source_with_platform(&fixture, "linux-pages", &borrowed, Some("linux"));
    let control = layers::logical_source(
        &fixture,
        "control-node",
        &[(
            "etc/kubernetes/manifests/kube-apiserver.yaml",
            b"apiVersion: v1\nkind: Pod\nmetadata:\n  name: kube-apiserver\nspec:\n  containers:\n    - name: kube-apiserver\n      image: registry.k8s.io/kube-apiserver:v1.31.0\n",
        )],
    );
    let expected = files
        .iter()
        .skip(30)
        .enumerate()
        .map(|(index, (path, bytes))| {
            (
                format!("linux-pages-file-{}", index + 30),
                (path.clone(), infrastructure::hashing::sha256_bytes(bytes)),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let mut request = fixture.request(vec![capture.clone(), control.clone()]);
    request.goals.insert(StructureGoal::Analyze);
    request
        .analysis_profiles
        .extend(["guest-linux-artifacts".into(), "kubernetes-metadata".into()]);
    assert!(!request.source_scope.contains(&excluded));
    request.resource_policy.active_work_items = 4;
    request.resource_policy.page_rows = 3;
    let owner = runs::running(
        &fixture.connection,
        &request,
        "linux-pages",
        "attempt",
        "owner",
    );
    let mut registry = ExecutableRegistry::new(16).unwrap();
    register_requested_analysis(
        &mut registry,
        &request.goals,
        &request.analysis_profiles,
        vec![],
        NativeProcessingSettings {
            analysis_mode: Default::default(),
            max_workers: None,
            projection_policy: Default::default(),
        },
        Default::default(),
        None,
    )
    .unwrap();
    let submission = StructureSubmission::from_registered(&request).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let execute = || {
        let mut seeds = analysis_source_seeds(
            &fixture.connection,
            fixture.root.path(),
            &capture,
            &source_scope_id(&request).unwrap(),
            LayerAnalysisProfile::GuestLinuxArtifacts,
            "linux-files",
        )
        .unwrap();
        seeds.extend(
            analysis_source_seeds(
                &fixture.connection,
                fixture.root.path(),
                &control,
                &source_scope_id(&request).unwrap(),
                LayerAnalysisProfile::KubernetesMetadata,
                "control-plane",
            )
            .unwrap(),
        );
        run(
            RuntimeStart {
                connection: &fixture.connection,
                case_root: fixture.root.path(),
                request: &request,
                submission: &submission,
                registry: &registry,
                owner: &owner,
                cancel: &cancel,
            },
            seeds,
            vec![],
        )
    };
    let report = execute().unwrap_or_else(|error| {
        panic!(
            "runtime failed with {error:?}, retained case {}",
            fixture.root.path().display()
        )
    });
    let receipts = verify_results(&fixture, &owner, &expected, &cancel);
    assert_eq!(report.activity_count, 43);
    assert_eq!(report.failed_activity_count, 0);
    assert!(report.resident_window.peak_activities <= 4);
    assert!(report.resident_window.retained_publication_guards <= 2);
    assert!(report.goals_complete(), "{:?}", report.goal_results);
    let restored = execute().unwrap();
    assert_eq!(restored.failed_activity_count, 0);
    assert!(restored.resident_window.retained_publication_guards <= 2);
    assert!(restored.goals_complete(), "{:?}", restored.goal_results);
    assert_eq!(
        receipts,
        verify_results(&fixture, &owner, &expected, &cancel)
    );
    fixture.root.disable_cleanup(false);
}

fn verify_results(
    fixture: &fixture::Fixture,
    owner: &RunOwner,
    expected: &BTreeMap<String, (String, String)>,
    cancel: &AtomicBool,
) -> BTreeSet<String> {
    let inputs = results::read(
        &fixture.connection,
        fixture.root.path(),
        owner,
        "layer-analysis-inputs",
    );
    assert_eq!(inputs.len(), 21);
    let mut pages = inputs
        .iter()
        .map(|result| &result.output["guestPage"])
        .collect::<Vec<_>>();
    pages.sort_by_key(|page| page["ordinal"].as_u64().unwrap());
    assert!(pages
        .iter()
        .any(|page| page["candidates"]["entries"].as_array().unwrap().is_empty()));
    let mut cursor = serde_json::Value::Null;
    let mut count = 0u64;
    for (ordinal, page) in pages.iter().enumerate() {
        assert_eq!(page["ordinal"], ordinal);
        assert_eq!(page["inputCursor"], cursor);
        assert_eq!(page["previousCandidates"], count);
        assert_eq!(page["candidates"]["recordCount"], 3);
        count += page["candidates"]["entries"].as_array().unwrap().len() as u64;
        cursor = page["candidates"]["nextCursor"].clone();
        assert_eq!(cursor.is_null(), ordinal == 20);
    }
    assert_eq!(count, 33);
    let outputs = results::read(
        &fixture.connection,
        fixture.root.path(),
        owner,
        "guest-linux-artifacts",
    );
    assert_eq!(outputs.len(), 21);
    let control = results::read(
        &fixture.connection,
        fixture.root.path(),
        owner,
        "kubernetes-metadata",
    );
    assert_eq!(control.len(), 1);
    assert_eq!(control[0].receipt.source_revision.source_id, "control-node");
    assert_eq!(control[0].output["controlPlaneObserved"], true);
    let mut actual = BTreeMap::new();
    for output in &outputs {
        let manifest = serde_json::from_value(output.output["candidatePages"].clone()).unwrap();
        analysis_page_visitor::visit_analysis_pages(
            fixture.root.path(),
            &output.receipt.source_revision,
            &manifest,
            cancel,
            |value| {
                let file = value["fileId"].as_str().unwrap().to_owned();
                let record = (
                    value["path"].as_str().unwrap().to_owned(),
                    value["sha256"].as_str().unwrap().to_owned(),
                );
                assert!(actual.insert(file, record).is_none());
                assert!(!value["artifacts"].as_array().unwrap().is_empty());
                Ok(())
            },
        )
        .unwrap();
    }
    assert_eq!(&actual, expected);
    inputs
        .iter()
        .chain(outputs.iter())
        .chain(control.iter())
        .map(|result| result.receipt.id.clone())
        .collect()
}
#[path = "support/runtime_report_test_ext.rs"]
pub mod runtime_report_test_ext;
use runtime_report_test_ext::RuntimeReportTestExt;
use structure_runtime;
