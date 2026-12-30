use crate::{catalog_fixture, discovery_fixture};

use std::{collections::BTreeSet, path::PathBuf};

use domain::{
    structure::{ActivityState, StructureBootstrapSourceKind},
    DataSourceId, DataSourceKind, DataSourcePlatform,
};
use structure_runtime::structure_runtime::native_source_seed;
use structure_runtime::structure_runtime::register_native_catalog;
use structure_runtime::structure_runtime::register_native_ceph;
use structure_runtime::structure_runtime::register_native_discovery;
use structure_runtime::structure_runtime::registered_registry;
use structure_runtime::structure_runtime::run;
use structure_runtime::structure_runtime::source_scope_id;
use structure_runtime::structure_runtime::NativeActivityResult;
use structure_runtime::structure_runtime::NativeCatalogInput;
use structure_runtime::structure_runtime::NativeCephResult;
use structure_runtime::structure_runtime::RuntimeStart;

#[test]
#[ignore = "requires FORENSICS_CEPH_INPUTS_JSON with explicit real RAW/E01 source paths"]
fn real_authorized_osd_set_reconstructs_rbd_without_case_source_enumeration() {
    let (fixture, request, report) = reconstruct_from_environment(
        "FORENSICS_CEPH_INPUTS_JSON",
        "real-ceph-reconstruction",
        false,
    );
    let mut admitted = request
        .source_scope
        .iter()
        .map(|capture| domain::structure::canonical_identity("source-capture-v1", capture).unwrap())
        .collect::<BTreeSet<_>>();
    for result in report.native_results.values() {
        admitted.insert(
            domain::structure::canonical_identity("source-capture-v1", result.source_capture())
                .unwrap(),
        );
    }
    let rbd = report
        .native_results
        .values()
        .filter_map(|result| match result {
            NativeActivityResult::Ceph(NativeCephResult::Rbd(result)) => Some(result),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(
        !rbd.is_empty(),
        "the supplied evidence must contain a reconstructable RBD image"
    );
    for result in rbd {
        assert!(result.plan.coverage.is_complete());
        assert_eq!(result.inputs, result.plan.inputs);
        assert!(result.inputs.iter().all(|input| admitted.contains(
            &domain::structure::canonical_identity("source-capture-v1", &input.capture).unwrap(),
        )));
        NativeCephResult::Rbd(result.clone())
            .validate_stored(&fixture.connection, fixture.root.path(), &fixture.cancel)
            .unwrap();
        let encoded = serde_json::to_value(NativeCephResult::Rbd(result.clone())).unwrap();
        let decoded: NativeCephResult = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded.source_capture(), &result.capture);
    }
    assert!(report
        .activities
        .iter()
        .any(|activity| activity.state == ActivityState::Succeeded));
}

#[test]
#[ignore = "requires FORENSICS_CEPH_INCOMPLETE_INPUTS_JSON with real readable OSD metadata and missing replicas"]
fn incomplete_real_rbd_inventory_retains_metadata_and_reports_the_missing_target_member() {
    let (_, _, report) = reconstruct_from_environment(
        "FORENSICS_CEPH_INCOMPLETE_INPUTS_JSON",
        "incomplete-ceph-reconstruction",
        false,
    );
    let plans = report
        .native_results
        .values()
        .filter_map(|result| match result {
            NativeActivityResult::Ceph(NativeCephResult::Discovery(result)) => Some(&result.rbd),
            _ => None,
        })
        .flatten()
        .filter(|plan| !plan.coverage.is_complete())
        .collect::<Vec<_>>();
    assert!(
        !plans.is_empty(),
        "the supplied incomplete evidence must contain actual RBD header metadata"
    );
    let final_plans = plans.iter().copied().filter(|plan| {
        !plans.iter().any(|candidate| {
            candidate.descriptor_blake3 == plan.descriptor_blake3
                && candidate.inputs.len() > plan.inputs.len()
                && plan
                    .inputs
                    .iter()
                    .all(|input| candidate.inputs.contains(input))
        })
    });
    for plan in final_plans {
        let target = structure_runtime::structure_runtime::rbd_plan_target(plan).unwrap();
        let result = report
            .target_results
            .iter()
            .find(|result| result.target_id == target.identity().unwrap())
            .expect("an incomplete discovered image must retain its target result");
        assert_eq!(
            result.status,
            domain::structure::TargetStatus::NeedsEvidence
        );
        assert_eq!(
            result.error,
            Some(domain::structure::TargetFailure::MissingEvidence {
                requirement: domain::structure::EvidenceRequirement::Member,
            })
        );
        let domain::structure::TargetCoverage::Bytes(coverage) = &result.coverage else {
            panic!()
        };
        assert_eq!(coverage.unknown, coverage.requested);
        assert!(coverage.verified.is_empty());
        assert!(plan.coverage.observed_count < plan.coverage.expected_count);
    }
}

#[test]
#[ignore = "requires FORENSICS_CEPH_INPUTS_JSON with at least two real OSD sources from one cluster"]
fn authorized_osds_from_different_batches_share_the_same_native_cluster() {
    let (fixture, request, report) =
        reconstruct_from_environment("FORENSICS_CEPH_INPUTS_JSON", "separate-ceph-sets", true);
    let sources = report
        .native_results
        .values()
        .filter_map(|result| match result {
            NativeActivityResult::Ceph(NativeCephResult::Source { evidence, .. }) => Some(evidence),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(sources.len() >= 2, "{:?}", report.activities);
    let clusters = sources
        .iter()
        .flat_map(|source| &source.inventories)
        .filter_map(|inventory| inventory.ceph_fsid.as_deref())
        .collect::<BTreeSet<_>>();
    assert_eq!(clusters.len(), 1);
    let discoveries = report
        .native_results
        .values()
        .filter_map(|result| match result {
            NativeActivityResult::Ceph(NativeCephResult::Discovery(result)) => Some(result),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(discoveries
        .iter()
        .any(|result| result.inputs.len() == sources.len()));
    let members = persistence_sqlite::repositories::LinuxImportSetRepo::new(&fixture.connection);
    for discovery in discoveries {
        for input in &discovery.inputs {
            assert!(request.source_scope.contains(&input.capture));
            assert!(members
                .find_member_by_source(&input.capture.source.source_id)
                .unwrap()
                .is_some());
        }
        assert!(discovery.rbd.iter().all(|plan| plan
            .inputs
            .iter()
            .all(|input| discovery.inputs.contains(input))));
    }
}

fn register_import_set(
    fixture: &catalog_fixture::Fixture,
    input: &mut NativeCatalogInput,
    index: usize,
) {
    use persistence_sqlite::repositories::LinuxImportSetMemberRecord;
    use persistence_sqlite::repositories::LinuxImportSetRecord;
    use persistence_sqlite::repositories::LinuxImportSetRepo;
    let id = format!("ceph-set-{index}");
    let sets = LinuxImportSetRepo::new(&fixture.connection);
    sets.insert(&LinuxImportSetRecord {
        id: id.clone(),
        case_id: fixture.case_id.0.clone(),
        name: id.clone(),
        root_path: input
            .import_config
            .source_path
            .parent()
            .unwrap()
            .to_string_lossy()
            .into(),
        import_state: "importing".into(),
        member_count: 1,
        ready_count: 0,
        failed_count: 0,
        last_error: None,
    })
    .unwrap();
    sets.insert_member(&LinuxImportSetMemberRecord {
        import_set_id: id.clone(),
        member_index: 0,
        source_path: input.import_config.source_path_display.clone(),
        source_kind: input.import_config.kind.to_string(),
        data_source_id: Some(input.capture.source.source_id.clone()),
        import_state: "pending".into(),
        last_error: None,
    })
    .unwrap();
    input.import_config.import_set = Some(import_core::pipeline::ImportSetMemberConfig {
        import_set_id: id,
        member_index: 0,
        member_count: 1,
    });
}

fn reconstruct_from_environment(
    variable: &str,
    run_name: &str,
    separate_collections: bool,
) -> (
    catalog_fixture::Fixture,
    domain::structure::StructureRequest,
    structure_runtime::structure_runtime::RuntimeReport,
) {
    let mut fixture = catalog_fixture::Fixture::new();
    let paths: Vec<PathBuf> = serde_json::from_str(
        &std::env::var(variable).expect("explicit real Ceph input paths are required"),
    )
    .expect("Ceph inputs must be a JSON array of source paths");
    assert!(!paths.is_empty());
    let mut inputs = paths
        .iter()
        .map(|path| {
            let config = import_core::pipeline::prepare_import_source_config(
                path.to_str().unwrap(),
                DataSourcePlatform::Linux,
                None,
            )
            .unwrap();
            let bootstrap_kind = match config.kind {
                DataSourceKind::Raw => StructureBootstrapSourceKind::RawFile,
                DataSourceKind::E01 => StructureBootstrapSourceKind::E01File,
                _ => panic!("Ceph acceptance requires a real RAW/E01 source"),
            };
            let capture = discovery_fixture::freeze(&mut fixture, path, bootstrap_kind);
            let mut config = config;
            config.existing_data_source_id = Some(DataSourceId(capture.source.source_id.clone()));
            NativeCatalogInput {
                capture,
                import_config: config,
                job_id: fixture.job_id.clone(),
                max_import_workers: None,
            }
        })
        .collect::<Vec<_>>();
    if separate_collections {
        for (index, input) in inputs.iter_mut().enumerate() {
            register_import_set(&fixture, input, index);
        }
    }
    let mut request = fixture.request(inputs.iter().map(|input| input.capture.clone()).collect());
    request.resource_policy.bytes = 1536 * 1024 * 1024;
    request.resource_policy.active_work_items = 1024;
    let scope = source_scope_id(&request).unwrap();
    let seeds = request
        .source_scope
        .iter()
        .map(|capture| native_source_seed(&fixture.connection, capture, &scope).unwrap())
        .collect();
    let mut registry = registered_registry().unwrap();
    register_native_discovery(&mut registry).unwrap();
    register_native_catalog(&mut registry, inputs, None, None).unwrap();
    register_native_ceph(&mut registry).unwrap();
    let owner = fixture.running(&request, run_name);
    let report = run(
        RuntimeStart {
            connection: &mut fixture.connection,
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
    .unwrap();
    (fixture, request, report)
}
