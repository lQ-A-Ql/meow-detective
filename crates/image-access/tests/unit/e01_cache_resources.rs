use super::*;
use evidence_core::reader::{ReaderAdmission, ReaderResourceHold};
use std::io::Read;

static CACHE_TEST: Mutex<()> = Mutex::new(());

#[test]
fn cache_clear_on_poison() {
    let _serial = CACHE_TEST.lock().unwrap();
    let (path, plan) = fixture_plan(Arc::new(AtomicBool::new(false)));
    let mut expected = [0; 14];
    plan.open_reader()
        .unwrap()
        .read_exact(&mut expected)
        .unwrap();
    let _reader = open_e01_reader_cached(&path, "poison").unwrap();
    assert!(std::panic::catch_unwind(|| {
        let _lock = E01_READER_CACHE.lock().unwrap();
        panic!("poison the registry lock");
    })
    .is_err());
    let mut actual = [0; 14];
    open_e01_reader_cached(&path, "poison")
        .unwrap()
        .read_exact(&mut actual)
        .unwrap();
    assert_eq!(actual, expected);
    clear_e01_reader_cache_for_case("poison");
}

struct ReaderSlot;
impl ReaderAdmission for ReaderSlot {
    fn acquire(&self) -> std::io::Result<Arc<dyn ReaderResourceHold>> {
        Ok(Arc::new(()))
    }
}
struct ReleaseProbe(Arc<AtomicBool>);
impl Drop for ReleaseProbe {
    fn drop(&mut self) {
        assert!(
            E01_READER_CACHE.try_lock().is_ok(),
            "metadata released under cache index lock"
        );
        self.0.store(true, Ordering::Release);
    }
}
fn fixture_plan(released: Arc<AtomicBool>) -> (PathBuf, E01OpenPlan) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/e01/tiny.E01")
        .canonicalize()
        .unwrap();
    let plan = E01Reader::open(&path)
        .unwrap()
        .open_plan()
        .unwrap()
        .with_resources(Arc::new(ReleaseProbe(released)), Arc::new(ReaderSlot));
    (path, plan)
}

#[test]
fn e01_pressure_eviction_releases_metadata_outside_index_lock_without_cancelling_case() {
    let _serial = CACHE_TEST.lock().unwrap();
    let released = Arc::new(AtomicBool::new(false));
    let (path, plan) = fixture_plan(released.clone());
    let case = "unit-e01-idle-eviction";
    let cancel = registry().bucket(case).cancel.clone();
    registry().insert(&path, case, plan, &cancel).unwrap();
    evict_e01_plans_for_case(case);
    assert!(released.load(Ordering::Acquire));
    assert!(!cancel.load(Ordering::Acquire));
}

#[test]
fn borrowed_reader_keeps_shared_plan_hold_after_cache_eviction_until_last_drop() {
    let _serial = CACHE_TEST.lock().unwrap();
    let released = Arc::new(AtomicBool::new(false));
    let (path, plan) = fixture_plan(released.clone());
    let case = "unit-e01-borrowed-eviction";
    let cancel = registry().bucket(case).cancel.clone();
    let mut reader = plan.open_reader().unwrap();
    registry().insert(&path, case, plan, &cancel).unwrap();
    evict_e01_plans_for_case(case);
    assert!(!released.load(Ordering::Acquire));
    assert!(!cancel.load(Ordering::Acquire));
    let mut byte = [0; 1];
    reader.read_exact(&mut byte).unwrap();
    drop(reader);
    assert!(released.load(Ordering::Acquire));
}

#[test]
fn analysis_reuses_metadata_but_replaces_a_retired_factory_reader_route() {
    use reader_budget::reader::ResourceRoute;
    let _serial = CACHE_TEST.lock().unwrap();
    let root = global_pool();
    let previous = root.bounded_scope(root.static_limits(), None).unwrap();
    let previous_pool = previous.pool();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/e01/tiny.E01")
        .canonicalize()
        .unwrap();
    let original = Arc::new(SharedPlan {
        plan: open_e01_plan(
            &path,
            Some(&AtomicBool::new(false)),
            None,
            ResourceRoute::for_pool(previous_pool.clone()),
        )
        .unwrap(),
    });
    let case = "unit-e01-analysis-reader-owner";
    register_factory_plan(case, &path, &original).unwrap();
    let mut borrowed = original.plan.open_reader().unwrap();
    drop(previous);
    assert!(!previous_pool.active());

    let next = root.bounded_scope(root.static_limits(), None).unwrap();
    let next_pool = next.pool();
    let analysis = {
        let _scope = next_pool.enter();
        acquire_analysis_plan(&path, case, &AtomicBool::new(false)).unwrap()
    };
    let analysis_copy = analysis.clone();
    let mut next_reader = std::thread::spawn(move || analysis_copy.plan.open_reader().unwrap())
        .join()
        .unwrap();
    assert_eq!(next_pool.snapshot().0.readers, 1);
    assert_eq!(next_pool.snapshot().0.metadata, 0);
    assert!(previous_pool.snapshot().0.metadata > 0);
    let mut byte = [0; 1];
    borrowed.read_exact(&mut byte).unwrap();
    next_reader.read_exact(&mut byte).unwrap();
    // Eviction and the new route do not cancel the original reader or transfer metadata.
    evict_e01_plans_for_case(case);
    drop((analysis, original, next_reader, borrowed));
    assert_eq!(
        next_pool.snapshot().0,
        reader_budget::resource_budget::Resources::default()
    );
    assert_eq!(
        previous_pool.snapshot().0,
        reader_budget::resource_budget::Resources::default()
    );
}
