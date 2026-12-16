use super as source_identity;

use std::{path::Path, sync::atomic::AtomicBool};

use domain::{structure::ByteRange, DataSourceKind};
use evidence_access::datasource_service::ImageCollectionPlan;
use evidence_access::datasource_service::LvmDiscoverySource;
use evidence_access::source_runtime::CollectionInput;
use evidence_access::source_runtime::SourceSnapshot;
use evidence_access::storage_pools::discover_volumes_from_collection;
use evidence_access::storage_pools::mapping_discovery_count;
use evidence_access::storage_pools::open_lvm_volume_reader;
use evidence_access::storage_pools::plan_lvm_range;
use evidence_access::storage_pools::LvmPlanError;
use evidence_access::storage_pools::LvmRangePlanError;

#[test]
fn cold_native_lvm_mapping_rejects_flat_vmdk_snapshot_with_omitted_extent() {
    let _budget = source_identity::NATIVE_BUDGET.lock().unwrap();
    let fixture = source_identity::native_fixture();
    let cancel = AtomicBool::new(false);
    let sources = fixture
        .plan
        .sources
        .iter()
        .enumerate()
        .map(|(index, source)| {
            let extent = Path::new(&source.source_path);
            let descriptor_path = fixture._workspace.path().join(format!("pv-{index}.vmdk"));
            let length = std::fs::metadata(extent).unwrap().len();
            assert_eq!(length % 512, 0);
            let descriptor = format!(
                "# Disk DescriptorFile\nversion=1\nCID=12345678\nparentCID=ffffffff\ncreateType=\"monolithicFlat\"\nRW {} FLAT \"{}\" 0\n",
                length / 512,
                extent.file_name().unwrap().to_str().unwrap(),
            );
            std::fs::write(&descriptor_path, descriptor).unwrap();
            LvmDiscoverySource::new(descriptor_path, DataSourceKind::Raw)
        })
        .collect::<Vec<_>>();
    let collection = ImageCollectionPlan::prepare(&sources, &cancel).unwrap();
    let mut plans = discover_volumes_from_collection(&collection, &cancel).unwrap();
    assert_eq!(plans.len(), 1);
    let plan = plans.pop().unwrap();
    assert_eq!(plan.logical_size, 80 * 1024 * 1024);
    assert_eq!(plan.sources.len(), 2);
    for source in &plan.sources {
        let content = source.content.physical_manifest().unwrap();
        assert_eq!(content.snapshot.paths().count(), 2);
        assert!(content.snapshot.contains(Path::new(&source.source_path)));
    }
    let range = ByteRange::new(0, plan.logical_size).unwrap();
    let valid = plan_lvm_range(&plan, range, &cancel).unwrap();
    assert_eq!(valid.native.spans.len(), 2);
    let mut reader = open_lvm_volume_reader(&plan, &cancel).unwrap();
    let (length, digest) = source_identity::hash_reader(&mut *reader);
    assert_eq!(length, plan.logical_size);
    assert_eq!(digest, source_identity::KERNEL_LV_SHA256);
    drop(reader);
    let discoveries = mapping_discovery_count();

    let mut changed = plan.clone();
    let mut incomplete = Vec::new();
    for source in &mut changed.sources {
        let descriptor_only =
            SourceSnapshot::capture(&[source.source_path.clone().into()]).unwrap();
        let CollectionInput::PhysicalManifest(content) = &mut source.content else {
            panic!("the real two-PV flat VMDK fixture must retain physical manifests");
        };
        assert_ne!(content.snapshot, descriptor_only);
        content.snapshot = descriptor_only.clone();
        content.validate().unwrap();
        content.snapshot.validate().unwrap();
        assert_eq!(content.snapshot.paths().count(), 1);
        incomplete.push(descriptor_only);
    }
    changed.source_snapshot = SourceSnapshot::merged(&incomplete);
    changed.validate().unwrap();
    changed.source_snapshot.validate().unwrap();
    assert_ne!(
        serde_json::to_value(&changed.sources).unwrap(),
        serde_json::to_value(&plan.sources).unwrap()
    );

    // Every claimed native observation is current and the descriptor still
    // resolves to real PV bytes. The distinct cold key must reject the omitted
    // extent rather than caching metadata with an incomplete backing identity.
    let error = plan_lvm_range(&changed, range, &cancel)
        .err()
        .expect("a cold mapping must compare claimed snapshot members with actual RAW backing");
    let LvmRangePlanError::Plan(LvmPlanError::Io(error)) = error else {
        panic!("expected a physical snapshot identity error, got {error:?}");
    };
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    assert_eq!(mapping_discovery_count(), discoveries);
}
