use transport::CommandError;

use super::{MaterializationContext, MaterializationLayer, MaterializationOutcome};

struct MdRaidLayer;
struct LvmLayer;
struct BtrfsLayer;

static MDRAID_LAYER: MdRaidLayer = MdRaidLayer;
static LVM_LAYER: LvmLayer = LvmLayer;
static BTRFS_LAYER: BtrfsLayer = BtrfsLayer;

impl MaterializationLayer for MdRaidLayer {
    fn id(&self) -> &'static str {
        "mdraid"
    }

    fn dependencies(&self) -> &'static [&'static str] {
        &[]
    }

    fn materialize(
        &self,
        context: &MaterializationContext<'_>,
    ) -> Result<MaterializationOutcome, CommandError> {
        match super::super::mdraid::materialize_nested_mdraid_catalogs(
            context.connection,
            context.job_repo,
            context.job,
            context.app,
            context.summary,
            context.cancel,
        ) {
            super::super::mdraid::MdRaidOutcome::Ready(sources) => {
                Ok(MaterializationOutcome::Ready(sources))
            }
            super::super::mdraid::MdRaidOutcome::Cancelled => Ok(MaterializationOutcome::Cancelled),
            super::super::mdraid::MdRaidOutcome::Failed(error) => Err(error),
        }
    }
}

impl MaterializationLayer for LvmLayer {
    fn id(&self) -> &'static str {
        "lvm"
    }

    fn dependencies(&self) -> &'static [&'static str] {
        &["mdraid"]
    }

    fn materialize(
        &self,
        context: &MaterializationContext<'_>,
    ) -> Result<MaterializationOutcome, CommandError> {
        match super::super::lvm::materialize_logical_volumes(
            context.connection,
            context.job_repo,
            context.job,
            context.app,
            context.summary,
            context.cancel,
        ) {
            super::super::lvm::LvmOutcome::Ready(sources) => {
                Ok(MaterializationOutcome::Ready(sources))
            }
            super::super::lvm::LvmOutcome::Cancelled => Ok(MaterializationOutcome::Cancelled),
            super::super::lvm::LvmOutcome::Failed(error) => Err(error),
        }
    }
}

impl MaterializationLayer for BtrfsLayer {
    fn id(&self) -> &'static str {
        "btrfs"
    }

    fn dependencies(&self) -> &'static [&'static str] {
        &["mdraid", "lvm"]
    }

    fn materialize(
        &self,
        context: &MaterializationContext<'_>,
    ) -> Result<MaterializationOutcome, CommandError> {
        match super::super::btrfs::materialize_pools(
            context.connection,
            context.job_repo,
            context.job,
            context.app,
            context.summary,
            context.cancel,
        )? {
            Some(sources) => Ok(MaterializationOutcome::Ready(sources)),
            None => Ok(MaterializationOutcome::Cancelled),
        }
    }
}

pub(crate) fn registered_layers() -> &'static [&'static dyn MaterializationLayer] {
    static LAYERS: [&dyn MaterializationLayer; 3] = [&BTRFS_LAYER, &LVM_LAYER, &MDRAID_LAYER];
    &LAYERS
}
