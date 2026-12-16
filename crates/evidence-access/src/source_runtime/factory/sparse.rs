use std::{
    io,
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use evidence_core::{ReaderCapabilities, SharedReaderFactory};
use image_android::AndroidSparseReader;

use super::super::{
    resources::{self, ReaderBudget, ResourceRoute},
    snapshot::SourceSnapshot,
    SourceInvalidated,
};
use super::OpenFactory;

pub(super) fn factory(path: &Path, cancel: &AtomicBool) -> io::Result<SharedReaderFactory> {
    super::check_cancel(cancel)?;
    let parse = resources::raw_parse(Some(cancel))?;
    let path = path.canonicalize()?;
    let snapshot = SourceSnapshot::capture(std::slice::from_ref(&path))?;
    let template = AndroidSparseReader::open(&path).map_err(open_error)?;
    snapshot.validate()?;
    let size = template.logical_size();
    let reader_bytes = template
        .metadata_bytes()
        .saturating_mul(2)
        .saturating_add(1024 * 1024);
    let metadata_bytes = snapshot.metadata_bytes().max(65536);
    let metadata_identity = Some(snapshot.metadata_identity());
    drop(template);
    let metadata = Arc::new(
        parse
            .shrink(source_kernel::resources::Resources {
                bytes: metadata_bytes,
                metadata: metadata_bytes,
                ..Default::default()
            })
            .map_err(source_kernel::resources::ResourceError::into_io)?,
    );
    let route = ResourceRoute::default();
    let opener_snapshot = snapshot.clone();
    Ok(Arc::new(OpenFactory {
        opener: move |cancel: &AtomicBool, _| {
            super::check_cancel(cancel)?;
            opener_snapshot.validate()?;
            let reader = AndroidSparseReader::open(&path).map_err(open_error)?;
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
