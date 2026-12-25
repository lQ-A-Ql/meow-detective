use std::{fs::File, io::Read, path::PathBuf, sync::atomic::AtomicBool};

use chrono::Utc;
use domain::{
    structure::{
        AcquisitionId, NativeObjectId, RevisionConsistency, SourceRevisionContent,
        SourceRevisionRef, StorageObjectVersion, StorageObjectVersionKind, StructureViewAttempt,
    },
    DataSource, DataSourceId, DataSourceKind, DataSourceProvenance,
};
use evidence_access::storage_pools as mdraid;
use evidence_access::storage_pools::MdRaidArrayPlan;
use persistence_source::runtime::partition_projection_marker;
use persistence_source::store;
use persistence_sqlite::repositories::CatalogPublicationRepo;
use persistence_sqlite::repositories::DataSourceProcessingPhaseRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::ProcessingPhase;
use persistence_sqlite::repositories::ProcessingPhaseClaim;
use persistence_sqlite::repositories::ProcessingPhaseCompletion;
use persistence_sqlite::repositories::ProcessingPhaseTransition;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StorageObjectRecord;
use persistence_sqlite::repositories::StorageObjectRepo;
use persistence_sqlite::repositories::StructureViewAttemptRepo;

use crate::support::Fixture;

pub struct RegisteredArray {
    pub source: SourceRevisionRef,
    pub parents: Vec<SourceRevisionRef>,
    pub size: u64,
    pub physical_bytes: u64,
    pub oracle: Vec<u8>,
}

pub fn array(fixture: &Fixture) -> RegisteredArray {
    let array = direct_array(fixture, "mdraid/raid0-v12");
    let expected = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/mdraid/oracle.bin");
    assert!(array.oracle.starts_with(&std::fs::read(expected).unwrap()));
    array
}

pub fn lvm_pv_array(fixture: &Fixture) -> RegisteredArray {
    direct_array(fixture, "storage-combinations/md-lvm-ext4")
}

fn direct_array(fixture: &Fixture, profile: &str) -> RegisteredArray {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small")
        .join(profile);
    let mut parents = Vec::new();
    let mut paths = Vec::new();
    let mut physical_bytes = 0;
    for index in 0..2 {
        let path = fixture.root.path().join(format!("md-member-{index}.raw"));
        std::io::copy(
            &mut flate2::read::GzDecoder::new(
                File::open(root.join(format!("member-{index}.raw.gz"))).unwrap(),
            ),
            &mut File::create(&path).unwrap(),
        )
        .unwrap();
        let bytes = std::fs::read(&path).unwrap();
        physical_bytes += bytes.len() as u64;
        parents.push(fixture.register(
            &format!("md-physical-{index}"),
            DataSourceKind::Raw,
            path.clone(),
            &bytes,
            &[],
        ));
        paths.push(path);
    }
    let kind = DataSourceKind::Raw;
    let members = paths
        .iter()
        .map(|path| {
            evidence_access::datasource_service::LvmDiscoverySource::new(path, kind.clone())
        })
        .collect::<Vec<_>>();
    let mut plans = discover_mdraid_for_test(&members).unwrap();
    assert_eq!(plans.len(), 1);
    let plan = plans.pop().unwrap();
    let mut native = mdraid::open_mdraid_reader(&plan, &AtomicBool::new(false)).unwrap();
    let size = native.logical_size();
    let mut oracle = vec![0; 2 * 1024 * 1024];
    native.read_exact(&mut oracle).unwrap();
    drop(native);
    register_array(fixture, &plan, parents, size, physical_bytes, oracle)
}

pub fn cross_pv_lvm_array(fixture: &Fixture) -> RegisteredArray {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/lvm-native/mdraid-cross-pv-ext4");
    let mut parents = Vec::new();
    let mut paths = Vec::new();
    let mut physical_bytes = 0;
    for index in 0..2 {
        let path = fixture.root.path().join(format!("cross-pv-{index}.raw"));
        std::io::copy(
            &mut flate2::read::GzDecoder::new(
                File::open(root.join(format!("pv-{index}.raw.gz"))).unwrap(),
            ),
            &mut File::create(&path).unwrap(),
        )
        .unwrap();
        let bytes = std::fs::read(&path).unwrap();
        physical_bytes += bytes.len() as u64;
        parents.push(fixture.register(
            &format!("cross-pv-physical-{index}"),
            DataSourceKind::Raw,
            path.clone(),
            &bytes,
            &[],
        ));
        paths.push(path);
    }
    let kind = DataSourceKind::Raw;
    let members = paths
        .iter()
        .map(|path| {
            evidence_access::datasource_service::LvmDiscoverySource::new(path, kind.clone())
        })
        .collect::<Vec<_>>();
    let mut plans = discover_mdraid_for_test(&members).unwrap();
    assert_eq!(plans.len(), 1);
    let plan = plans.pop().unwrap();
    assert!(plan
        .members
        .iter()
        .all(|member| matches!(member.origin, mdraid::MdRaidMemberOrigin::Lvm { .. })));
    let mut oracle = Vec::new();
    flate2::read::GzDecoder::new(File::open(root.join("md-readback.raw.gz")).unwrap())
        .read_to_end(&mut oracle)
        .unwrap();
    let size = oracle.len() as u64;
    assert_eq!(size, 30 * 1024 * 1024);
    oracle.truncate(2 * 1024 * 1024);
    register_array(fixture, &plan, parents, size, physical_bytes, oracle)
}

fn register_array(
    fixture: &Fixture,
    plan: &MdRaidArrayPlan,
    parents: Vec<SourceRevisionRef>,
    size: u64,
    physical_bytes: u64,
    oracle: Vec<u8>,
) -> RegisteredArray {
    let fingerprint = mdraid::mdraid_array_fingerprint(plan).unwrap();
    let source = DataSource {
        id: DataSourceId(mdraid::mdraid_registered_source_id(
            &plan.array_uuid,
            &fingerprint,
            &parents,
        )),
        name: "Verified native MD array".into(),
        kind: DataSourceKind::MdRaid,
        source_path: mdraid::write_mdraid_descriptor(fixture.root.path(), plan).unwrap(),
        imported_at: Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    let mut storage =
        persistence_source::control::source_storage(&source.id.0, Some("linux"), None);
    storage.import_state = "ready_metadata".into();
    DataSourceRepo::new(&fixture.conn)
        .insert_with_storage(&fixture.case_id, &source, &storage)
        .unwrap();
    let reference = bind_version(fixture, &source, plan, &parents, &fingerprint, size);
    publish_metadata(fixture, &source, &fingerprint);
    RegisteredArray {
        source: reference,
        parents,
        size,
        physical_bytes,
        oracle,
    }
}

fn bind_version(
    fixture: &Fixture,
    source: &DataSource,
    plan: &MdRaidArrayPlan,
    parents: &[SourceRevisionRef],
    fingerprint: &str,
    size: u64,
) -> SourceRevisionRef {
    let revisions = SourceRevisionRepo::new(&fixture.conn);
    revisions
        .bind_inputs(&fixture.case_id.0, &source.id.0, parents)
        .unwrap();
    let native = NativeObjectId::new(
        "fs-lvm",
        "mdraid.array_uuid",
        hex::encode(plan.array_uuid),
        domain::structure::canonical_identity("md-test-inputs-v1", parents).unwrap(),
    )
    .unwrap();
    let acquisition = AcquisitionId(native.scope.clone());
    let mut native_versions = Vec::new();
    for member in &plan.members {
        let version = mdraid::mdraid_native_version(&member.superblock);
        if !native_versions.contains(&version) {
            native_versions.push(version);
        }
    }
    let version = StorageObjectVersion::new(
        native,
        revisions.acquisition_ids(parents).unwrap(),
        source.id.0.clone(),
        source.id.0.clone(),
        "fs-lvm/mdraid-v3".into(),
        "mdraid-policy-v1".into(),
        fingerprint.into(),
        parents.to_vec(),
        native_versions,
        RevisionConsistency::Coherent,
        StorageObjectVersionKind::DerivedOutput,
    )
    .unwrap();
    let objects = StorageObjectRepo::new(&fixture.conn);
    objects
        .insert_if_absent(&StorageObjectRecord {
            id: version.storage_object_id.clone(),
            case_id: fixture.case_id.0.clone(),
            object_kind: "md_raid".into(),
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
            &SourceRevisionContent::derived(acquisition, size, version.id.0),
            true,
        )
        .unwrap()
}

pub(super) fn publish_metadata(fixture: &Fixture, source: &DataSource, fingerprint: &str) {
    let control =
        persistence_source::control::open_source_db(fixture.root.path(), &source.id).unwrap();
    persistence_source::repositories::DataSourceRepo::new(&control)
        .upsert_source_local_metadata(&fixture.case_id, source)
        .unwrap();
    let phases = DataSourceProcessingPhaseRepo::new(&fixture.conn);
    let ProcessingPhaseClaim::Acquired(claim) = phases
        .claim(
            &source.id,
            ProcessingPhase::Catalog,
            1,
            fingerprint,
            "native-md-test",
        )
        .unwrap()
    else {
        panic!("new native array must acquire its publication");
    };
    let attempt = claim.attempt_id.as_deref().unwrap();
    let store = persistence_source::runtime::open_store_for_write(&control)
        .unwrap()
        .unwrap();
    let (keyspace, key, marker) = partition_projection_marker(&source.id.0).unwrap();
    store
        .write_envelope(keyspace, key, &marker, store::PersistMode::SyncAll)
        .unwrap();
    drop(store);
    super::support::registered_source::seal(&control, &source.id.0, attempt, fingerprint);
    let store = persistence_source::runtime::require_source_store(&control).unwrap();
    let generation = persistence_source::control::generation_name(&control).unwrap();
    let digest = store::read_source_generation_manifest_at_path(store.path(), &source.id.0)
        .unwrap()
        .immutable_data_digest;
    StructureViewAttemptRepo::new(&fixture.conn)
        .bind(
            &fixture.case_id.0,
            &StructureViewAttempt {
                derived_source_id: source.id.0.clone(),
                input_fingerprint: fingerprint.into(),
                attempt_id: attempt.into(),
                owner_id: "native-md-test".into(),
                generation,
                receipt: digest.clone(),
            },
        )
        .unwrap();
    let publications = CatalogPublicationRepo::new(&fixture.conn);
    let publication = publications
        .prepare(
            &source.id,
            attempt,
            fingerprint,
            &persistence_source::control::canonical_source_db_rel_path(&source.id),
            &digest,
        )
        .unwrap();
    publications
        .mark_published(&source.id, attempt, &publication.seal)
        .unwrap();
    phases
        .finish(
            &source.id,
            ProcessingPhase::Catalog,
            ProcessingPhaseCompletion::new(
                1,
                fingerprint,
                "native-md-test",
                attempt,
                ProcessingPhaseTransition::ready("{}"),
            ),
        )
        .unwrap();
    persistence_source::publication::verify_registered_catalog(
        &fixture.conn,
        fixture.root.path(),
        &fixture.case_id,
        &source.id,
    )
    .unwrap();
}

fn discover_mdraid_for_test(
    sources: &[evidence_access::datasource_service::LvmDiscoverySource],
) -> Result<
    Vec<evidence_access::storage_pools::MdRaidArrayPlan>,
    evidence_access::storage_pools::MdRaidPlanError,
> {
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let plan = evidence_access::datasource_service::ImageCollectionPlan::prepare(sources, &cancel)?;
    evidence_access::storage_pools::discover_mdraid_from_collection(&plan, &cancel)
}
