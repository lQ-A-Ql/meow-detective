use std::{fs::File, io::Read, path::PathBuf, sync::atomic::AtomicBool};

use chrono::Utc;
use domain::{
    structure::{
        AcquisitionId, NativeObjectId, RevisionConsistency, SourceRevisionContent,
        SourceRevisionRef, StorageObjectVersion, StorageObjectVersionKind,
    },
    DataSource, DataSourceId, DataSourceKind, DataSourceProvenance,
};
use evidence_access::datasource_service::ImageCollectionPlan;
use evidence_access::datasource_service::LvmDiscoverySource;
use evidence_access::storage_pools as lvm;
use evidence_access::storage_pools::LvmVolumePlan;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StorageObjectRecord;
use persistence_sqlite::repositories::StorageObjectRepo;

use crate::support::Fixture;

pub struct RegisteredVolume {
    pub source: SourceRevisionRef,
    pub parents: Vec<SourceRevisionRef>,
    pub size: u64,
    pub oracle: Vec<u8>,
}

pub fn volume(fixture: &Fixture) -> RegisteredVolume {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/lvm-native/shared-ext4");
    let mut parents = Vec::new();
    let mut sources = Vec::new();
    for index in 0..2 {
        let path = fixture.root.path().join(format!("lvm-pv-{index}.raw"));
        std::io::copy(
            &mut flate2::read::GzDecoder::new(
                File::open(root.join(format!("pv-{index}.raw.gz"))).unwrap(),
            ),
            &mut File::create(&path).unwrap(),
        )
        .unwrap();
        let content = std::fs::read(&path).unwrap();
        parents.push(fixture.register(
            &format!("lvm-physical-{index}"),
            DataSourceKind::Raw,
            path.clone(),
            &content,
            &[],
        ));
        sources.push(LvmDiscoverySource::new(path, DataSourceKind::Raw));
    }
    let cancel = AtomicBool::new(false);
    let collection = ImageCollectionPlan::prepare(&sources, &cancel).unwrap();
    let mut plans = lvm::discover_volumes_from_collection(&collection, &cancel).unwrap();
    assert_eq!(plans.len(), 1);
    let plan = plans.pop().unwrap();
    let mut native = lvm::open_lvm_volume_reader(&plan, &cancel).unwrap();
    let mut oracle = vec![0; 2 * 1024 * 1024];
    native.read_exact(&mut oracle).unwrap();
    drop(native);
    let fingerprint = lvm::lvm_volume_fingerprint(&plan).unwrap();
    let source = DataSource {
        id: DataSourceId(lvm::lvm_registered_source_id(
            &plan.vg_uuid,
            &plan.lv_uuid,
            &fingerprint,
            &parents,
        )),
        name: "Registered native LVM volume".into(),
        kind: DataSourceKind::LvmLogicalVolume,
        source_path: lvm::write_lvm_descriptor(fixture.root.path(), &plan).unwrap(),
        imported_at: Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    let mut storage =
        persistence_source::control::source_storage(&source.id.0, Some("linux"), None);
    storage.import_state = "ready_metadata".into();
    DataSourceRepo::new(&fixture.conn)
        .insert_with_storage(&fixture.case_id, &source, &storage)
        .unwrap();
    let reference = bind_version(fixture, &source, &plan, &parents, &fingerprint);
    crate::registered_md::publish_metadata(fixture, &source, &fingerprint);
    RegisteredVolume {
        source: reference,
        parents,
        size: plan.logical_size,
        oracle,
    }
}

fn bind_version(
    fixture: &Fixture,
    source: &DataSource,
    plan: &LvmVolumePlan,
    parents: &[SourceRevisionRef],
    fingerprint: &str,
) -> SourceRevisionRef {
    let revisions = SourceRevisionRepo::new(&fixture.conn);
    revisions
        .bind_inputs(&fixture.case_id.0, &source.id.0, parents)
        .unwrap();
    let native = NativeObjectId::new(
        "fs-lvm",
        "lvm.lv_uuid",
        evidence_access::datasource_service::normalize_lvm_uuid_for_match(&plan.lv_uuid),
        domain::structure::canonical_identity("lvm-test-inputs-v1", parents).unwrap(),
    )
    .unwrap();
    let acquisition = AcquisitionId(native.scope.clone());
    let version = StorageObjectVersion::new(
        native,
        revisions.acquisition_ids(parents).unwrap(),
        source.id.0.clone(),
        source.id.0.clone(),
        lvm::LVM_ADAPTER_VERSION.into(),
        lvm::LVM_POLICY_VERSION.into(),
        fingerprint.into(),
        parents.to_vec(),
        vec![lvm::lvm_native_version(plan)],
        RevisionConsistency::Coherent,
        StorageObjectVersionKind::DerivedOutput,
    )
    .unwrap();
    let objects = StorageObjectRepo::new(&fixture.conn);
    objects
        .insert_if_absent(&StorageObjectRecord {
            id: version.storage_object_id.clone(),
            case_id: fixture.case_id.0.clone(),
            object_kind: "logical_volume".into(),
            name: source.name.clone(),
            identity_state: "proven".into(),
            status: "discovered".into(),
            provenance_json: serde_json::to_string(plan).unwrap(),
        })
        .unwrap();
    objects.bind_version(&fixture.case_id.0, &version).unwrap();
    revisions
        .bind(
            &fixture.case_id.0,
            &source.id.0,
            &SourceRevisionContent::derived(acquisition, plan.logical_size, version.id.0),
            true,
        )
        .unwrap()
}
