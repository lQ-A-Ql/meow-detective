use super::*;
use evidence_core::reader::{ReaderAdmission, ReaderResourceHold};
use std::io::Read;

static CACHE_TEST: Mutex<()> = Mutex::new(());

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
