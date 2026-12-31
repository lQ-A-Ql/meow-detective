//! Handle-free, byte-bounded E01 plans; resource waits never hold the cache lock.
use crate::e01_plan::{open_e01_plan, SharedPlan};
use image_e01::{E01OpenPlan, E01Reader};
use reader_budget::resource_budget::{global_pool, register_reclaimer, PressureReclaimer, MIB};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, LazyLock, Mutex, Weak,
    },
};

pub const E01_READER_CACHE_PER_CASE_MAX_SIZE: usize = 16;
const CASE_BYTES: u64 = 258 * MIB;
const GLOBAL_BYTES: u64 = 258 * MIB;
const MAX_CASES: usize = 32;
struct PlanEntry {
    plan: E01OpenPlan,
    used: u64,
}
struct Bucket {
    plans: HashMap<PathBuf, PlanEntry>,
    used: u64,
    cancel: Arc<AtomicBool>,
}
struct E01ReaderCacheRegistry {
    buckets: HashMap<String, Bucket>,
    flags: HashMap<String, Weak<AtomicBool>>,
    clock: u64,
    factories: HashMap<(String, PathBuf), Vec<Weak<SharedPlan>>>,
    detached: Vec<E01OpenPlan>,
}
impl E01ReaderCacheRegistry {
    fn new() -> Self {
        Self {
            buckets: HashMap::new(),
            flags: HashMap::new(),
            clock: 0,
            factories: HashMap::new(),
            detached: Vec::new(),
        }
    }
    fn tick(&mut self) -> u64 {
        self.clock = self.clock.wrapping_add(1);
        self.clock
    }
    fn bucket(&mut self, case: &str) -> &mut Bucket {
        let used = self.tick();
        if !self.buckets.contains_key(case) {
            self.flags.retain(|_, v| v.strong_count() > 0);
            let cancel = self
                .flags
                .get(case)
                .and_then(Weak::upgrade)
                .unwrap_or_else(|| Arc::new(AtomicBool::new(false)));
            self.flags.insert(case.into(), Arc::downgrade(&cancel));
            if self.buckets.len() >= MAX_CASES {
                if let Some(old) = self
                    .buckets
                    .iter()
                    .min_by_key(|(_, b)| b.used)
                    .map(|(k, _)| k.clone())
                {
                    if let Some(bucket) = self.buckets.remove(&old) {
                        self.detached
                            .extend(bucket.plans.into_values().map(|entry| entry.plan));
                    }
                }
            }
            self.buckets.insert(
                case.into(),
                Bucket {
                    plans: HashMap::new(),
                    used,
                    cancel,
                },
            );
        }
        let bucket = self.buckets.get_mut(case).expect("bucket inserted");
        bucket.used = used;
        bucket
    }
    fn lookup(&mut self, path: &Path, case: &str) -> (Option<E01OpenPlan>, Arc<AtomicBool>) {
        let shared = self
            .factories
            .get_mut(&(case.into(), path.into()))
            .and_then(|plans| {
                plans.retain(|p| p.strong_count() > 0);
                plans.iter().rev().find_map(Weak::upgrade)
            });
        let used = self.clock.wrapping_add(1);
        let bucket = self.bucket(case);
        if let Some(shared) = shared {
            return (Some(shared.plan.clone()), bucket.cancel.clone());
        }
        let plan = bucket.plans.get_mut(path).map(|e| {
            e.used = used;
            e.plan.clone()
        });
        (plan, bucket.cancel.clone())
    }
    fn insert(
        &mut self,
        path: &Path,
        case: &str,
        plan: E01OpenPlan,
        cancel: &Arc<AtomicBool>,
    ) -> std::io::Result<()> {
        if cancel.load(Ordering::Acquire) {
            self.detached.push(plan);
            return Err(std::io::Error::other(reader_budget::SourceInvalidated));
        }
        let used = self.clock.wrapping_add(1);
        let mut detached = Vec::new();
        let bucket = self.bucket(case);
        if !Arc::ptr_eq(cancel, &bucket.cancel) {
            self.detached.push(plan);
            return Err(std::io::Error::other(reader_budget::SourceInvalidated));
        }
        if plan.metadata_bytes() > CASE_BYTES {
            self.detached.push(plan);
            return Ok(());
        }
        if let Some(old) = bucket.plans.insert(path.into(), PlanEntry { plan, used }) {
            detached.push(old.plan);
        }
        while bucket.plans.len() > E01_READER_CACHE_PER_CASE_MAX_SIZE
            || bucket
                .plans
                .values()
                .map(|e| e.plan.metadata_bytes())
                .sum::<u64>()
                > CASE_BYTES
        {
            if let Some(old) = bucket
                .plans
                .iter()
                .min_by_key(|(_, e)| e.used)
                .map(|(p, _)| p.clone())
            {
                if let Some(entry) = bucket.plans.remove(&old) {
                    detached.push(entry.plan);
                }
            } else {
                break;
            }
        }
        self.detached.extend(detached);
        while self
            .buckets
            .values()
            .flat_map(|b| b.plans.values())
            .map(|e| e.plan.metadata_bytes())
            .sum::<u64>()
            > GLOBAL_BYTES
        {
            let old = self
                .buckets
                .iter()
                .flat_map(|(case, b)| {
                    b.plans
                        .iter()
                        .map(move |(p, e)| (case.clone(), p.clone(), e.used))
                })
                .min_by_key(|e| e.2);
            if let Some((case, path, _)) = old {
                if let Some(entry) = self
                    .buckets
                    .get_mut(&case)
                    .expect("existing bucket")
                    .plans
                    .remove(&path)
                {
                    self.detached.push(entry.plan);
                }
            } else {
                break;
            }
        }
        Ok(())
    }
    fn clear_case(&mut self, case: &str) {
        self.factories.retain(|(key, _), _| key != case);
        if let Some(flag) = self.flags.remove(case).and_then(|f| f.upgrade()) {
            flag.store(true, Ordering::Release);
        }
        self.evict_case(case);
    }
    fn evict_case(&mut self, case: &str) {
        if let Some(bucket) = self.buckets.remove(case) {
            self.detached
                .extend(bucket.plans.into_values().map(|entry| entry.plan));
        }
    }
    fn clear(&mut self) {
        for bucket in self.buckets.drain().map(|(_, bucket)| bucket) {
            self.detached
                .extend(bucket.plans.into_values().map(|entry| entry.plan));
        }
        self.flags.retain(|_, flag| flag.strong_count() > 0);
    }
}
struct CacheReclaimer;

impl PressureReclaimer for CacheReclaimer {
    fn reclaim_idle(&self) {
        clear_e01_reader_cache();
    }
}

static E01_READER_CACHE: LazyLock<Mutex<E01ReaderCacheRegistry>> = LazyLock::new(|| {
    static RECLAIMER: LazyLock<Arc<CacheReclaimer>> = LazyLock::new(|| Arc::new(CacheReclaimer));
    register_reclaimer(RECLAIMER.clone());
    Mutex::new(E01ReaderCacheRegistry::new())
});
// The guard detaches cache owners while locked and always releases their
// potentially large metadata allocations only after dropping the registry lock.
struct RegistryGuard(Option<std::sync::MutexGuard<'static, E01ReaderCacheRegistry>>);
impl std::ops::Deref for RegistryGuard {
    type Target = E01ReaderCacheRegistry;
    fn deref(&self) -> &Self::Target {
        self.0.as_deref().expect("registry guard is live")
    }
}
impl std::ops::DerefMut for RegistryGuard {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.0.as_deref_mut().expect("registry guard is live")
    }
}
impl Drop for RegistryGuard {
    fn drop(&mut self) {
        let detached = std::mem::take(&mut self.detached);
        drop(self.0.take());
        drop(detached);
    }
}
fn registry() -> RegistryGuard {
    let guard = E01_READER_CACHE.lock().unwrap_or_else(|p| {
        let mut r = p.into_inner();
        r.clear();
        E01_READER_CACHE.clear_poison();
        r
    });
    RegistryGuard(Some(guard))
}
pub fn clear_e01_reader_cache() {
    registry().clear();
}
pub fn clear_e01_reader_cache_for_case(case_id: &str) {
    registry().clear_case(case_id);
    // Case cancellation shares the resource notification with reader/work waiters.
    global_pool().changes().notify();
}
pub fn evict_e01_plans_for_case(case_id: &str) {
    registry().evict_case(case_id);
}
pub fn register_factory_plan(
    case: &str,
    path: &Path,
    plan: &Arc<SharedPlan>,
) -> std::io::Result<()> {
    let mut cache = registry();
    cache.factories.retain(|_, refs| {
        refs.retain(|r| r.strong_count() > 0);
        !refs.is_empty()
    });
    cache
        .factories
        .entry((case.into(), path.into()))
        .or_default()
        .push(Arc::downgrade(plan));
    let cancel = cache.bucket(case).cancel.clone();
    cache.insert(path, case, plan.plan.clone(), &cancel)
}
fn case_plan(
    path: &Path,
    case: &str,
    operation: Option<&AtomicBool>,
) -> std::io::Result<(E01OpenPlan, Arc<AtomicBool>)> {
    let path = path.canonicalize()?;
    let (cached, cancel) = registry().lookup(&path, case);
    let plan = match cached {
        Some(plan) => plan,
        None => {
            let plan = open_e01_plan(&path, operation, Some(cancel.clone()), Default::default())?;
            registry().insert(&path, case, plan.clone(), &cancel)?;
            plan
        }
    };
    Ok((plan, cancel))
}

pub fn acquire_analysis_plan(
    path: &Path,
    case: &str,
    cancel: &AtomicBool,
) -> std::io::Result<Arc<SharedPlan>> {
    let path = path.canonicalize()?;
    let (plan, case_cancel) = case_plan(&path, case, Some(cancel))?;
    plan.validate_snapshot()?;
    // Only immutable metadata is shared with a previous factory. Reader work
    // belongs to this caller, not to a potentially retired cached task route.
    let admission = case_reader_admission(&plan, case_cancel);
    let plan = Arc::new(SharedPlan {
        plan: plan.with_reader_admission(admission),
    });
    register_factory_plan(case, &path, &plan)?;
    Ok(plan)
}

fn case_reader_admission(
    plan: &E01OpenPlan,
    cancel: Arc<AtomicBool>,
) -> Arc<dyn evidence_core::reader::ReaderAdmission> {
    use reader_budget::reader::{CaseReaderAdmission, ReaderBudget, ResourceRoute};
    let route = global_pool()
        .routed()
        .map(ResourceRoute::for_pool)
        .unwrap_or_default();
    Arc::new(CaseReaderAdmission {
        budget: ReaderBudget {
            bytes: plan.reader_memory_bound(),
            handles: plan.segment_count() as u64,
            route,
        },
        cancel,
    })
}

pub fn open_e01_reader_cached(path: &Path, case: &str) -> std::io::Result<E01Reader> {
    let (plan, cancel) = case_plan(path, case, None)?;
    let admission = case_reader_admission(&plan, cancel);
    plan.with_reader_admission(admission).open_reader()
}

#[cfg(test)]
#[path = "../tests/unit/e01_cache_resources.rs"]
mod tests;
