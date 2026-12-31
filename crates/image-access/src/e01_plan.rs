use std::{io, path::Path, sync::atomic::AtomicBool, sync::Arc};

use evidence_core::reader::ReaderAdmission;
use image_e01::{E01OpenPlan, E01Reader};
use reader_budget::{
    reader::{CaseReaderAdmission, ReaderBudget, ResourceRoute},
    resource_budget::{global_pool, ResourceError, ResourceKind, Resources, MIB},
};

pub struct SharedPlan {
    pub plan: E01OpenPlan,
}

pub fn open_e01_plan(
    path: &Path,
    cancel: Option<&AtomicBool>,
    case_cancel: Option<Arc<AtomicBool>>,
    route: ResourceRoute,
) -> io::Result<E01OpenPlan> {
    let segments = image_e01::existing_segment_paths(path, 512)?;
    let pool = route
        .allocation_pool()
        .unwrap_or_else(|| global_pool().clone());
    let (plan, parse) =
        E01Reader::open_admitted_plan(path, segments.len() as u32, cancel, |charge| {
            if cancel.is_some_and(|token| token.load(std::sync::atomic::Ordering::Acquire)) {
                return Err(ResourceError::Cancelled.into_io());
            }
            // Never wait for growth while holding the inventory permit.
            pool.try_acquire(
                Resources {
                    bytes: charge.bytes,
                    metadata: charge.metadata,
                    handles: charge.handles,
                    ..Default::default()
                },
                None,
            )
            .map_err(ResourceError::into_io)
        })?;
    let bytes = plan.metadata_bytes();
    let budget = ReaderBudget {
        bytes: plan.reader_memory_bound(),
        handles: plan.segment_count() as u64,
        route,
    };
    if budget.bytes > 192 * MIB {
        return Err(ResourceError::Limit {
            resource: ResourceKind::Bytes,
            required: budget.bytes,
            limit: 192 * MIB,
        }
        .into_io());
    }
    let metadata = parse
        .shrink(Resources {
            bytes,
            metadata: bytes,
            ..Default::default()
        })
        .map_err(ResourceError::into_io)?;
    let admission: Arc<dyn ReaderAdmission> = match case_cancel {
        Some(cancel) => Arc::new(CaseReaderAdmission { budget, cancel }),
        None => Arc::new(budget),
    };
    Ok(plan.with_resources(Arc::new(metadata), admission))
}
