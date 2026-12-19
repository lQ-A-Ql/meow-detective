use std::{
    io,
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use evidence_core::{ReaderCapabilities, SharedReaderFactory};
use image_android::AndroidSparseReader;
use source_kernel::resources::ResourcePool;

use super::super::{
    resources::{ReaderBudget, ResourceRoute},
    snapshot::SourceSnapshot,
    SourceInvalidated,
};
use super::OpenFactory;

pub(super) fn factory(
    path: &Path,
    cancel: &AtomicBool,
    pool: ResourcePool,
) -> io::Result<SharedReaderFactory> {
    super::check_cancel(cancel)?;
    let reserve =
        |bytes, metadata, handles| super::admit_open(&pool, cancel, bytes, metadata, handles);
    let _handle = reserve(0, 0, 1)?;
    let path = path.canonicalize()?;
    let snapshot_bytes = 8192 + path.as_os_str().len() as u64 * 8;
    let metadata = Arc::new(reserve(snapshot_bytes, snapshot_bytes, 0)?);
    let snapshot = SourceSnapshot::capture(std::slice::from_ref(&path))?;
    let mut holds = Vec::new();
    let mut admitted = 0;
    let template = AndroidSparseReader::open_with_admission(&path, u64::MAX, |bytes, overlap| {
        let demand = bytes.saturating_sub(admitted);
        holds.push(reserve(demand, demand, 0)?);
        admitted = admitted.max(bytes);
        if overlap != 0 {
            Ok(Some(Box::new(reserve(overlap, 0, 0)?)))
        } else {
            Ok(None)
        }
    })
    .map_err(open_error)?;
    snapshot.validate()?;
    let size = template.logical_size();
    let mapping_bytes = template.metadata_bytes();
    let reader_bytes = mapping_bytes.saturating_mul(2).saturating_add(1024 * 1024);
    let metadata_identity = Some(snapshot.metadata_identity());
    drop(template);
    drop(holds);
    let route = ResourceRoute::for_pool(pool);
    let opener_snapshot = snapshot.clone();
    Ok(Arc::new(OpenFactory {
        opener: move |cancel: &AtomicBool, _| {
            super::check_cancel(cancel)?;
            opener_snapshot.validate()?;
            // ReaderBudget owns this peak before reopening; growth may not
            // exceed the size captured by its admitted template.
            let reader =
                AndroidSparseReader::open_with_admission(&path, mapping_bytes, |_, _| Ok(None))
                    .map_err(open_error)?;
            if reader.logical_size() != size {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    SourceInvalidated,
                ));
            }
            opener_snapshot.validate()?;
            Ok(reader)
        },
        validator: Box::new(move || snapshot.validate()),
        metadata_identity,
        size,
        granularity: 4096,
        capabilities: ReaderCapabilities {
            independent_cursor: true,
            max_concurrent_readers: usize::MAX,
            stable_snapshot: true,
        },
        route: route.clone(),
        reader_bytes,
        resources: Some((
            ReaderBudget {
                bytes: reader_bytes,
                handles: 1,
                route,
            },
            metadata,
        )),
    }))
}

fn open_error(error: image_android::SparseImageError) -> io::Error {
    match error {
        image_android::SparseImageError::Io(error) => error,
        image_android::SparseImageError::MetadataLimit { required, limit } => {
            source_kernel::resources::ResourceError::Limit {
                resource: domain::structure::ResourceKind::Bytes,
                required,
                limit,
            }
            .into_io()
        }
        error => io::Error::new(io::ErrorKind::InvalidData, error),
    }
}
