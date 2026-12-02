#[path = "support/native_catalog_runtime_fixture.rs"]
mod catalog_fixture;
#[path = "support/native_discovery_fixture.rs"]
mod discovery_fixture;

use std::{collections::BTreeSet, path::PathBuf};

use domain::{
    structure::{ActivityState, StructureBootstrapSourceKind},
    DataSourceId, DataSourceKind, DataSourcePlatform,
};
use structure_runtime::structure_runtime::{
    native_catalog::{register_native_catalog, NativeCatalogInput},
    native_ceph::{register_native_ceph, NativeCephResult},
    native_discovery::{native_source_seed, register_native_discovery},
    registered_registry, run, source_scope_id, NativeActivityResult, RuntimeStart,
};

#[test]
#[ignore = "requires FORENSICS_CEPH_INPUTS_JSON with explicit real RAW/E01 source paths"]
fn real_authorized_osd_set_reconstructs_rbd_without_case_source_enumeration() {
    let (fixture, request, report) =
        reconstruct_from_environment("FORENSICS_CEPH_INPUTS_JSON", "real-ceph-reconstruction");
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
    for plan in plans {
        let target =
            structure_runtime::structure_runtime::native_ceph::rbd_plan_target(plan).unwrap();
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

fn reconstruct_from_environment(
    variable: &str,
    run_name: &str,
) -> (
    catalog_fixture::Fixture,
    domain::structure::StructureRequest,
    structure_runtime::structure_runtime::RuntimeReport,
) {
    let fixture = catalog_fixture::Fixture::new();
    let paths: Vec<PathBuf> = serde_json::from_str(
        &std::env::var(variable).expect("explicit real Ceph input paths are required"),
    )
    .expect("Ceph inputs must be a JSON array of source paths");
    assert!(!paths.is_empty());
    let inputs = paths
        .iter()
        .map(|path| {
            let config = import_core::import_precheck::prepare_import_source_config(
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
            let capture = discovery_fixture::freeze(&fixture, path, bootstrap_kind);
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
    .unwrap();
    (fixture, request, report)
}
