use evidence_access::btrfs_pool::{self, BtrfsPoolPlan, BtrfsSourceError};
use persistence_source::publication::catalog_publication::{
    self as publication, StructureBuildRequest,
};
use std::sync::Arc;

pub(super) fn execute(
    request: &mut StructureBuildRequest<'_>,
    plan: &BtrfsPoolPlan,
    deadline_unix_ms: Option<u64>,
) -> Result<(), BtrfsSourceError> {
    let data_source = request.source;
    let cancel = request.cancel;
    import_core::catalog_build::build_and_publish(request, BtrfsSourceError::from, |source| {
        populate(data_source, cancel, plan, source, deadline_unix_ms)
    })
}

fn populate(
    data_source: &domain::DataSource,
    cancel: &std::sync::atomic::AtomicBool,
    plan: &BtrfsPoolPlan,
    source: &mut persistence_source::SourceWriteSession,
    deadline_unix_ms: Option<u64>,
) -> Result<(), BtrfsSourceError> {
    let filesystem = Arc::new(btrfs_pool::open_filesystem(plan, cancel)?);
    let factory = Arc::new(move || {
        Ok(Box::new(filesystem.as_ref().clone())
            as Box<dyn evidence_core::FileSystemReader + Send>)
    });
    import_core::catalog_build::enumerate_partition(
        source,
        data_source,
        0,
        "Btrfs",
        factory,
        plan.members.len() as u64 * 2 * 1024 * 1024,
        cancel,
        deadline_unix_ms,
    )?;
    publication::ensure_not_cancelled(cancel)?;
    Ok(())
}
