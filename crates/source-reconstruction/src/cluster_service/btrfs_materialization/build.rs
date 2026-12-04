use evidence_access::btrfs_pool::{self, BtrfsPoolPlan, BtrfsSourceError};
use persistence_source::publication::catalog_publication::{
    self as publication, StructureBuildRequest,
};
use std::sync::Arc;

pub(super) fn execute(
    request: &StructureBuildRequest<'_>,
    plan: &BtrfsPoolPlan,
    deadline_unix_ms: Option<u64>,
) -> Result<(), BtrfsSourceError> {
    import_core::catalog_build::build_and_publish(request, BtrfsSourceError::from, |source| {
        populate(request, plan, source, deadline_unix_ms)
    })
}

fn populate(
    request: &StructureBuildRequest<'_>,
    plan: &BtrfsPoolPlan,
    source: &rusqlite::Connection,
    deadline_unix_ms: Option<u64>,
) -> Result<(), BtrfsSourceError> {
    let filesystem = Arc::new(btrfs_pool::open_filesystem(plan, request.cancel)?);
    let factory = Arc::new(move || {
        Ok(Box::new(filesystem.as_ref().clone())
            as Box<dyn evidence_core::FileSystemReader + Send>)
    });
    import_core::catalog_build::enumerate_partition(
        source,
        request.source,
        0,
        "Btrfs",
        factory,
        plan.members.len() as u64 * 2 * 1024 * 1024,
        request.cancel,
        deadline_unix_ms,
    )?;
    publication::ensure_not_cancelled(request.cancel)?;
    Ok(())
}
