use std::{fs::File, path::PathBuf, sync::atomic::AtomicBool};

use domain::DataSourceKind;

use super::fixture::Fixture;

pub struct NativeFixture {
    pub case: Fixture,
    pub source: domain::DataSource,
    pub parents: Vec<domain::structure::SourceRevisionRef>,
    pub size: u64,
}

impl NativeFixture {
    pub fn capture(&self) -> domain::structure::SourceCaptureRef {
        let (source, content) =
            persistence_sqlite::repositories::SourceRevisionRepo::new(&self.case.connection)
                .current(&self.case.case_id.0, &self.source.id.0)
                .unwrap();
        domain::structure::SourceCaptureRef::new(source, content.acquisition_id).unwrap()
    }
}

pub fn md(profile: &str, count: usize, missing: &[u32]) -> NativeFixture {
    let mut case = Fixture::new();
    let kind = DataSourceKind::Raw;
    let paths = (0..count)
        .map(|index| image(&case, &format!("mdraid/{profile}/member-{index}.raw.gz")))
        .collect::<Vec<_>>();
    let admitted = paths
        .iter()
        .filter(|path| {
            let mut reader = evidence_core::RawImageReader::open(path).unwrap();
            let size = evidence_core::EvidenceReader::info(&reader).size;
            let slot = fs_lvm::mdraid::probe_superblock(&mut reader, size)
                .unwrap()
                .superblock
                .slot_index()
                .unwrap();
            !missing.contains(&slot)
        })
        .map(|source_path| {
            evidence_access::datasource_service::LvmDiscoverySource::new(source_path, kind.clone())
        })
        .collect::<Vec<_>>();
    let mut arrays = discover_mdraid_for_test(&admitted).unwrap();
    assert_eq!(arrays.len(), 1);
    let plan = arrays.pop().unwrap();
    let parents = super::native::register_inputs(&case, &plan.source_content);
    let source = source_reconstruction::cluster_service::materialize_mdraid_array_with_guard(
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
    let reader =
        evidence_access::storage_pools::open_mdraid_reader(&plan, &AtomicBool::new(false)).unwrap();
    let size = evidence_core::EvidenceReader::info(&reader).size;
    drop(reader);
    NativeFixture {
        case,
        source,
        parents,
        size,
    }
}

pub fn thin() -> NativeFixture {
    let mut case = Fixture::new();
    let path = image(&case, "lvm-native/thin/pv.raw.gz");
    let cancel = AtomicBool::new(false);
    let content = evidence_access::source_runtime::capture_source_content(
        &path,
        &DataSourceKind::Raw,
        &cancel,
    )
    .unwrap();
    let parents = super::native::register_inputs(&case, &[content.into()]);
    let plans = evidence_access::storage_pools::discover_volumes_from_registered_sources(
        &case.connection,
        case.root.path(),
        &[evidence_access::storage_pools::RegisteredPvInput {
            source: parents[0].clone(),
            offset: 0,
        }],
        &cancel,
    )
    .unwrap();
    let plan = plans
        .into_iter()
        .find(|plan| plan.lv_name == "thin")
        .unwrap();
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
    NativeFixture {
        case,
        source,
        parents,
        size: plan.logical_size,
    }
}

fn image(case: &Fixture, relative: &str) -> PathBuf {
    let input = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small")
        .join(relative);
    let path = case.root.path().join(input.file_stem().unwrap());
    std::io::copy(
        &mut flate2::read::GzDecoder::new(File::open(input).unwrap()),
        &mut File::create(&path).unwrap(),
    )
    .unwrap();
    path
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
