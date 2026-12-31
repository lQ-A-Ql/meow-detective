use std::io;
use std::path::Path;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use super::resources::{ReaderBudget, ResourceRoute};
use domain::DataSourceKind;
use evidence_core::{
    reader::ReaderAllocationScope, EvidenceReader, EvidenceReaderFactory, ReaderCapabilities,
    SharedReaderFactory,
};
use source_kernel::resources::{
    current_pool, ResourceError, ResourcePermit, ResourcePool, Resources,
};

type AllocationScope = Option<Arc<dyn ReaderAllocationScope>>;

mod raw;
#[cfg(feature = "android")]
mod sparse;

struct OpenFactory<F> {
    opener: F,
    validator: Box<dyn Fn() -> io::Result<()> + Send + Sync>,
    metadata_identity: Option<String>,
    size: u64,
    granularity: usize,
    capabilities: ReaderCapabilities,
    route: super::resources::ResourceRoute,
    reader_bytes: u64,
    resources: Option<(u64, Arc<dyn evidence_core::reader::ReaderResourceHold>)>,
}

impl<F, R> OpenFactory<F>
where
    F: Fn(&AtomicBool, AllocationScope) -> io::Result<R> + Send + Sync + 'static,
    R: EvidenceReader + 'static,
{
    fn try_open_reader(&self, cancel: &AtomicBool) -> io::Result<Box<dyn EvidenceReader>> {
        check_cancel(cancel)?;
        let scope = self.route.scope();
        let budget = self.resources.as_ref().map(|(handles, _)| {
            ReaderBudget::for_reader(self.reader_bytes, *handles, scope.clone())
        });
        let hold = budget
            .as_ref()
            .map(evidence_core::reader::ReaderAdmission::acquire)
            .transpose()?;
        let reader = Box::new((self.opener)(cancel, scope)?) as Box<dyn EvidenceReader>;
        check_cancel(cancel)?;
        if let (Some(hold), Some(budget), Some((_, metadata))) = (hold, budget, &self.resources) {
            Ok(Box::new(super::resources::BudgetedReader {
                reader,
                _hold: hold,
                _metadata: metadata.clone(),
                budget,
            }))
        } else {
            Ok(reader)
        }
    }
}

impl<F, R> EvidenceReaderFactory for OpenFactory<F>
where
    F: Fn(&AtomicBool, AllocationScope) -> io::Result<R> + Send + Sync + 'static,
    R: EvidenceReader + 'static,
{
    fn bind_reader_scope(&self, scope: Arc<dyn evidence_core::reader::ReaderAllocationScope>) {
        self.route.bind(scope);
    }
    fn reader_memory_bound(&self) -> u64 {
        self.reader_bytes
    }
    fn reader_scope(&self) -> Option<Arc<dyn evidence_core::reader::ReaderAllocationScope>> {
        self.route.scope()
    }
    fn open_reader(&self) -> io::Result<Box<dyn EvidenceReader>> {
        self.try_open_reader(&AtomicBool::new(false))
    }
    fn try_open_reader_with_cancel(
        &self,
        cancel: &AtomicBool,
    ) -> io::Result<Box<dyn EvidenceReader>> {
        self.try_open_reader(cancel)
    }
    fn logical_size(&self) -> u64 {
        self.size
    }
    fn preferred_read_granularity(&self) -> usize {
        self.granularity
    }
    fn capabilities(&self) -> ReaderCapabilities {
        self.capabilities
    }
    fn validate_snapshot(&self) -> io::Result<()> {
        (self.validator)().map_err(|error| io::Error::new(error.kind(), super::SourceInvalidated))
    }
    fn metadata_identity(&self) -> Option<&str> {
        self.metadata_identity.as_deref()
    }
}

pub fn open_factory(path: &Path, kind: &DataSourceKind) -> io::Result<SharedReaderFactory> {
    open_factory_with_cancel(path, kind, &std::sync::atomic::AtomicBool::new(false))
}
pub fn open_factory_with_cancel(
    path: &Path,
    kind: &DataSourceKind,
    cancel: &std::sync::atomic::AtomicBool,
) -> io::Result<SharedReaderFactory> {
    open_factory_in_pool(path, kind, cancel, None, current_pool())
}

/// Capture RAW/E01/device allocation ownership before parsing. Their returned
/// factories retain the pool across threads; other adapters keep their existing contracts.
pub fn open_factory_in_pool(
    path: &Path,
    kind: &DataSourceKind,
    cancel: &AtomicBool,
    case: Option<&str>,
    pool: ResourcePool,
) -> io::Result<SharedReaderFactory> {
    match kind {
        DataSourceKind::E01 => e01_factory(path, cancel, case, ResourceRoute::for_pool(pool)),
        DataSourceKind::Raw => {
            raw_factory(path, cancel, &pool, ResourceRoute::for_pool(pool.clone()))
        }
        #[cfg(feature = "android")]
        DataSourceKind::AndroidSparse => sparse::factory(path, cancel, pool),
        DataSourceKind::LocalDisk => device_factory(path, cancel, pool),
        DataSourceKind::MdRaid => mdraid_factory(path, cancel),
        DataSourceKind::LvmLogicalVolume => lvm_factory(path),
        _ => Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "source kind has no image reader factory",
        )),
    }
}

fn mdraid_factory(path: &Path, cancel: &AtomicBool) -> io::Result<SharedReaderFactory> {
    check_cancel(cancel)?;
    let path = path.to_path_buf();
    let descriptor_snapshot =
        super::snapshot::SourceSnapshot::capture(std::slice::from_ref(&path))?;
    let plan = crate::mdraid::read_mdraid_descriptor(&path).map_err(io::Error::other)?;
    let template = crate::mdraid::open_mdraid_reader(&plan, cancel)
        .map_err(crate::mdraid::MdRaidPlanError::into_io)?;
    let size = template.info().size;
    let metadata_identity =
        crate::mdraid::mdraid_array_fingerprint(&plan).map_err(io::Error::other)?;
    let reader_bytes = crate::mdraid::mdraid_reader_content_bytes(&plan);
    let route = super::resources::ResourceRoute::default();
    let plan = Arc::new(plan);
    let validation_plan = plan.clone();
    Ok(Arc::new(OpenFactory {
        opener: move |cancel: &AtomicBool, scope| {
            crate::mdraid::open_mdraid_reader_scoped(&plan, cancel, scope)
                .map_err(crate::mdraid::MdRaidPlanError::into_io)
        },
        validator: Box::new(move || {
            descriptor_snapshot.validate()?;
            validation_plan.source_snapshot.validate()
        }),
        metadata_identity: Some(metadata_identity),
        size,
        granularity: 512,
        capabilities: ReaderCapabilities {
            independent_cursor: true,
            max_concurrent_readers: usize::MAX,
            stable_snapshot: true,
        },
        route,
        reader_bytes: reader_bytes.saturating_add(1024 * 1024),
        resources: None,
    }))
}

fn lvm_factory(path: &Path) -> io::Result<SharedReaderFactory> {
    let path = path.to_path_buf();
    let descriptor_snapshot =
        super::snapshot::SourceSnapshot::capture(std::slice::from_ref(&path))?;
    let plan = crate::lvm::read_lvm_descriptor(&path).map_err(io::Error::other)?;
    let size = plan.logical_size;
    let metadata_identity = crate::lvm::lvm_volume_fingerprint(&plan).map_err(io::Error::other)?;
    let reader_bytes = crate::lvm::lvm_reader_content_bytes(&plan);
    let route = super::resources::ResourceRoute::default();
    let plan = Arc::new(plan);
    let validation_plan = plan.clone();
    Ok(Arc::new(OpenFactory {
        opener: move |cancel: &AtomicBool, scope| {
            crate::lvm::open_lvm_reader_scoped(&plan, cancel, scope).map_err(|error| match error {
                crate::lvm::LvmPlanError::Cancelled => {
                    io::Error::new(io::ErrorKind::Interrupted, error)
                }
                crate::lvm::LvmPlanError::Io(error) => error,
                error => io::Error::other(error),
            })
        },
        validator: Box::new(move || {
            descriptor_snapshot.validate()?;
            validation_plan.source_snapshot.validate()
        }),
        metadata_identity: Some(metadata_identity),
        size,
        granularity: 512,
        capabilities: ReaderCapabilities {
            independent_cursor: true,
            max_concurrent_readers: usize::MAX,
            stable_snapshot: true,
        },
        route,
        reader_bytes: reader_bytes.saturating_add(1024 * 1024),
        resources: None,
    }))
}

pub fn open_factory_for_case(
    path: &Path,
    kind: &DataSourceKind,
    cancel: &std::sync::atomic::AtomicBool,
    case: &str,
) -> io::Result<SharedReaderFactory> {
    open_factory_in_pool(path, kind, cancel, Some(case), current_pool())
}

pub(crate) fn open_collection_factory_for_case(
    path: &Path,
    kind: &DataSourceKind,
    cancel: &AtomicBool,
    case: &str,
) -> io::Result<SharedReaderFactory> {
    let pool = current_pool();
    let route = ResourceRoute::for_collection(pool.clone());
    match kind {
        DataSourceKind::E01 => e01_factory(path, cancel, Some(case), route),
        DataSourceKind::Raw => raw_factory(path, cancel, &pool, route),
        _ => Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "physical collection input requires a RAW or E01 image",
        )),
    }
}

pub fn open_reader_for_case(
    path: &Path,
    kind: &DataSourceKind,
    case: &str,
) -> io::Result<Box<dyn EvidenceReader>> {
    if *kind == DataSourceKind::E01 {
        return image_access::e01_reader_cache::open_e01_reader_cached(path, case)
            .map(|reader| Box::new(reader) as Box<dyn EvidenceReader>);
    }
    open_factory(path, kind)?.open_reader()
}

fn e01_factory(
    path: &Path,
    cancel: &std::sync::atomic::AtomicBool,
    case: Option<&str>,
    route: ResourceRoute,
) -> io::Result<SharedReaderFactory> {
    let path = path.canonicalize()?;
    let plan = image_access::e01_plan::open_e01_plan(&path, Some(cancel), None, route.clone())?;
    let reader_bytes = plan.reader_memory_bound();
    let reader_handles = plan.segment_count() as u64;
    let snapshot = super::snapshot::SourceSnapshot::capture(&plan.segment_paths())?;
    let metadata_identity = Some(snapshot.metadata_identity());
    let size = plan.logical_size();
    let plan = Arc::new(image_access::e01_plan::SharedPlan { plan });
    if let Some(case) = case {
        image_access::e01_reader_cache::register_factory_plan(case, &path, &plan)?;
    }
    let opener_plan = Arc::clone(&plan);
    Ok(Arc::new(OpenFactory {
        opener: move |_: &AtomicBool, scope| {
            opener_plan
                .plan
                .open_reader_with_admission(Arc::new(ReaderBudget::for_reader(
                    reader_bytes,
                    reader_handles,
                    scope,
                )))
        },
        validator: Box::new(move || {
            snapshot.validate()?;
            plan.plan.validate_snapshot()
        }),
        metadata_identity,
        size,
        granularity: 512,
        capabilities: ReaderCapabilities {
            independent_cursor: true,
            max_concurrent_readers: usize::MAX,
            stable_snapshot: true,
        },
        route,
        reader_bytes,
        resources: None,
    }))
}

fn raw_factory(
    path: &Path,
    cancel: &std::sync::atomic::AtomicBool,
    pool: &ResourcePool,
    route: ResourceRoute,
) -> io::Result<SharedReaderFactory> {
    let path = path.canonicalize()?;
    let (template, snapshot, metadata) = raw::open(&path, cancel, pool)?;
    let size = template.info().size;
    let handles = template.backing_paths().len() as u64;
    let mapping_bound = template
        .metadata_bytes()
        .saturating_mul(2)
        .saturating_add(1024 * 1024);
    if mapping_bound > 192 * source_kernel::resources::MIB {
        return Err(source_kernel::resources::ResourceError::Limit {
            resource: domain::structure::ResourceKind::Bytes,
            required: mapping_bound,
            limit: 192 * source_kernel::resources::MIB,
        }
        .into_io());
    }
    let reader_bytes = snapshot
        .metadata_bytes()
        .saturating_add(handles * 4096)
        .saturating_add(1024 * 1024);
    let readers = if template.info().kind == "raw" {
        usize::MAX
    } else {
        1
    };
    let template = Arc::new(template);
    let metadata = Arc::new((Arc::clone(&template), metadata));
    let metadata_identity = Some(snapshot.metadata_identity());
    let opener_snapshot = snapshot.clone();
    Ok(Arc::new(OpenFactory {
        opener: move |_: &AtomicBool, _| {
            opener_snapshot.validate()?;
            let reader = template.re_open()?;
            opener_snapshot.validate()?;
            Ok(reader)
        },
        validator: Box::new(move || snapshot.validate()),
        metadata_identity,
        size,
        granularity: 512,
        capabilities: ReaderCapabilities {
            max_concurrent_readers: readers,
            ..ReaderCapabilities::default()
        },
        route,
        reader_bytes,
        resources: Some((handles, metadata)),
    }))
}

pub(super) fn inspect_raw(path: &Path) -> io::Result<(String, super::snapshot::SourceSnapshot)> {
    let (plan, snapshot, metadata) = raw::open(path, &AtomicBool::new(false), &current_pool())?;
    let kind = plan.info().kind.clone();
    drop(plan);
    drop(metadata);
    Ok((kind, snapshot))
}

fn device_factory(
    path: &Path,
    cancel: &std::sync::atomic::AtomicBool,
    pool: ResourcePool,
) -> io::Result<SharedReaderFactory> {
    let parse = admit_open(&pool, cancel, 4096, 4096, 1)?;
    let template = evidence_core::LocalDiskReader::open(path)?;
    let size = template.info().size;
    let path = path.to_path_buf();
    drop(template);
    let metadata = Arc::new(
        parse
            .shrink(Resources {
                bytes: 4096,
                metadata: 4096,
                ..Default::default()
            })
            .map_err(ResourceError::into_io)?,
    );
    let route = super::resources::ResourceRoute::for_pool(pool);
    Ok(Arc::new(OpenFactory {
        opener: move |_: &AtomicBool, _| evidence_core::LocalDiskReader::open(&path),
        // A live device has no immutable metadata snapshot guarantee.
        validator: Box::new(|| Ok(())),
        metadata_identity: None,
        size,
        granularity: 512,
        capabilities: ReaderCapabilities {
            independent_cursor: true,
            max_concurrent_readers: 1,
            stable_snapshot: false,
        },
        route,
        reader_bytes: 1024 * 1024,
        resources: Some((1, metadata)),
    }))
}

fn admit_open(
    pool: &ResourcePool,
    cancel: &AtomicBool,
    bytes: u64,
    metadata: u64,
    handles: u64,
) -> io::Result<ResourcePermit> {
    check_cancel(cancel)?;
    // A parser already holds earlier allocations. Waiting at the root could
    // make it wait for its own handles or buffers to be released.
    pool.try_acquire(
        Resources {
            bytes,
            metadata,
            handles,
            ..Default::default()
        },
        None,
    )
    .map_err(ResourceError::into_io)
}

fn check_cancel(cancel: &AtomicBool) -> io::Result<()> {
    if cancel.load(Ordering::Acquire) {
        Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "reader opening cancelled",
        ))
    } else {
        Ok(())
    }
}
