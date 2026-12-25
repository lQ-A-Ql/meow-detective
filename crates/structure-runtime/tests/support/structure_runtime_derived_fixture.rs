use std::{fs::File, path::PathBuf, sync::atomic::AtomicBool};

use chrono::Utc;
use domain::{
    structure::{SourceCaptureRef, SourceRevisionContent, SourceRevisionRef},
    DataSource, DataSourceId, DataSourceKind, DataSourceProvenance,
};
use evidence_access::source_runtime::CollectionInput;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;

use super::fixture::Fixture;

pub struct NativeDerived {
    pub case: Fixture,
    pub source: DataSource,
    pub parents: Vec<SourceRevisionRef>,
    pub size: u64,
    pub expected: &'static str,
}

impl NativeDerived {
    pub fn md() -> Self {
        let mut case = Fixture::new();
        let paths = images(&case, "lvm-native/mdraid-cross-pv-ext4", "pv");
        let kind = DataSourceKind::Raw;
        let members = paths
            .iter()
            .map(|path| {
                evidence_access::datasource_service::LvmDiscoverySource::new(path, kind.clone())
            })
            .collect::<Vec<_>>();
        let mut arrays = discover_mdraid_for_test(&members).unwrap();
        assert_eq!(arrays.len(), 1);
        let array = arrays.pop().unwrap();
        let parents = register_inputs(&case, &array.source_content);
        let source = source_reconstruction::cluster_service::materialize_mdraid_array_with_guard(
            &mut case.connection,
            case.root.path(),
            &case.case_id,
            &array,
            &parents,
            &std::sync::atomic::AtomicBool::new(false),
            None,
            None,
        )
        .unwrap();
        Self {
            case,
            source,
            parents,
            size: 31_457_280,
            expected: "120e0787dfd4c42c09b97c85df2ff146b37341d1cdbbd94a81d188f97ab1fb49",
        }
    }

    pub fn lv() -> Self {
        let mut case = Fixture::new();
        let paths = images(&case, "lvm-native/shared-ext4", "pv");
        let cancel = AtomicBool::new(false);
        let collection = evidence_access::datasource_service::ImageCollectionPlan::prepare(
            &paths
                .iter()
                .map(|path| {
                    evidence_access::datasource_service::LvmDiscoverySource::new(
                        path,
                        DataSourceKind::Raw,
                    )
                })
                .collect::<Vec<_>>(),
            &cancel,
        )
        .unwrap();
        let mut volumes =
            evidence_access::storage_pools::discover_volumes_from_collection(&collection, &cancel)
                .unwrap();
        assert_eq!(volumes.len(), 1);
        let plan = volumes.pop().unwrap();
        let parents = register_inputs(
            &case,
            &plan
                .sources
                .iter()
                .map(|source| source.content.clone())
                .collect::<Vec<_>>(),
        );
        let source = source_reconstruction::cluster_service::materialize_lvm_volume_with_guard(
            &mut case.connection,
            case.root.path(),
            &case.case_id,
            &plan,
            &parents,
            &std::sync::atomic::AtomicBool::new(false),
            None,
            None,
        )
        .unwrap();
        Self {
            case,
            source,
            parents,
            size: 80 * 1024 * 1024,
            expected: "e8c4c41f356b5e202206ad532b467954e3fe3b5826de1f19f236c66f60849586",
        }
    }

    pub fn capture(&self) -> SourceCaptureRef {
        let (reference, content) = SourceRevisionRepo::new(&self.case.connection)
            .current(&self.case.case_id.0, &self.source.id.0)
            .unwrap();
        assert_eq!(content.logical_size, self.size);
        SourceCaptureRef::new(reference, content.acquisition_id).unwrap()
    }
}

fn images(case: &Fixture, profile: &str, prefix: &str) -> Vec<PathBuf> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small")
        .join(profile);
    (0..2)
        .map(|index| {
            let path = case.root.path().join(format!("native-pv-{index}.raw"));
            std::io::copy(
                &mut flate2::read::GzDecoder::new(
                    File::open(root.join(format!("{prefix}-{index}.raw.gz"))).unwrap(),
                ),
                &mut File::create(&path).unwrap(),
            )
            .unwrap();
            path
        })
        .collect()
}

pub(super) fn register_inputs(
    case: &Fixture,
    contents: &[CollectionInput],
) -> Vec<SourceRevisionRef> {
    contents
        .iter()
        .enumerate()
        .map(|(index, content)| {
            let content = content.physical_manifest().unwrap();
            let source = DataSource {
                id: DataSourceId(format!("physical-{index}")),
                name: format!("PV {index}"),
                kind: content.source_kind.clone(),
                source_path: PathBuf::from(&content.source_path),
                imported_at: Utc::now(),
                provenance: DataSourceProvenance::unknown(),
            };
            let mut storage = persistence_source::control::source_storage(&source.id.0, None, None);
            storage.import_state = "ready_metadata".into();
            DataSourceRepo::new(&case.connection)
                .insert_with_storage(&case.case_id, &source, &storage)
                .unwrap();
            let reference = SourceRevisionRepo::new(&case.connection)
                .bind(
                    &case.case_id.0,
                    &source.id.0,
                    &SourceRevisionContent::observed(
                        domain::structure::AcquisitionId(format!("native-capture-{index}")),
                        content.logical_size,
                        Some(content.metadata_identity()),
                    ),
                    true,
                )
                .unwrap();
            let control =
                persistence_source::control::open_source_db(case.root.path(), &source.id).unwrap();
            persistence_source::repositories::DataSourceRepo::new(&control)
                .upsert_source_local_metadata(&case.case_id, &source)
                .unwrap();
            evidence_access::source_runtime::persist_registered_content(
                &control, &reference, content,
            )
            .unwrap();
            reference
        })
        .collect()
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
