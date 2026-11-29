use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{atomic::AtomicBool, Arc},
};

use tauri::AppHandle;
use transport::CommandError;

use super::super::types::{BackgroundLinuxEvidenceSetImportJob, EvidenceSetImportSummary};

pub(super) struct MaterializationContext<'a> {
    pub connection: &'a rusqlite::Connection,
    pub job_repo: &'a super::JobRepo<'a>,
    pub job: &'a BackgroundLinuxEvidenceSetImportJob,
    pub app: Option<&'a AppHandle>,
    pub summary: &'a EvidenceSetImportSummary,
    pub cancel: &'a Arc<AtomicBool>,
}

pub(super) enum MaterializationOutcome {
    Ready(Vec<domain::DataSource>),
    Cancelled,
}

pub(super) trait MaterializationLayer: Send + Sync {
    fn id(&self) -> &'static str;
    fn dependencies(&self) -> &'static [&'static str];
    fn materialize(
        &self,
        context: &MaterializationContext<'_>,
    ) -> Result<MaterializationOutcome, CommandError>;
}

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
        match super::mdraid::materialize_nested_mdraid_catalogs(
            context.connection,
            context.job_repo,
            context.job,
            context.app,
            context.summary,
            context.cancel,
        ) {
            super::mdraid::MdRaidOutcome::Ready(sources) => {
                Ok(MaterializationOutcome::Ready(sources))
            }
            super::mdraid::MdRaidOutcome::Cancelled => Ok(MaterializationOutcome::Cancelled),
            super::mdraid::MdRaidOutcome::Failed(error) => Err(error),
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
        match super::lvm::materialize_logical_volumes(
            context.connection,
            context.job_repo,
            context.job,
            context.app,
            context.summary,
            context.cancel,
        ) {
            super::lvm::LvmOutcome::Ready(sources) => Ok(MaterializationOutcome::Ready(sources)),
            super::lvm::LvmOutcome::Cancelled => Ok(MaterializationOutcome::Cancelled),
            super::lvm::LvmOutcome::Failed(error) => Err(error),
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
        match super::btrfs::materialize_pools(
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

pub(super) fn registered_layers() -> &'static [&'static dyn MaterializationLayer] {
    static LAYERS: [&dyn MaterializationLayer; 3] = [&BTRFS_LAYER, &LVM_LAYER, &MDRAID_LAYER];
    &LAYERS
}

pub(super) fn materialize_layers(
    layers: &[&'static dyn MaterializationLayer],
    context: &MaterializationContext<'_>,
) -> Result<Option<BTreeMap<&'static str, Vec<domain::DataSource>>>, CommandError> {
    let order = dependency_order(layers)?;
    let mut outputs = BTreeMap::new();
    for layer in order {
        match layer.materialize(context)? {
            MaterializationOutcome::Ready(sources) => {
                outputs.insert(layer.id(), sources);
            }
            MaterializationOutcome::Cancelled => return Ok(None),
        }
    }
    Ok(Some(outputs))
}

fn dependency_order(
    layers: &[&'static dyn MaterializationLayer],
) -> Result<Vec<&'static dyn MaterializationLayer>, CommandError> {
    let mut known = BTreeSet::new();
    for layer in layers {
        if !known.insert(layer.id()) {
            return Err(CommandError::internal(
                "Derived materialization layer identity is duplicated",
            ));
        }
    }
    let mut completed = BTreeSet::new();
    let mut ordered = Vec::with_capacity(layers.len());
    while ordered.len() < layers.len() {
        let next = layers.iter().copied().find(|layer| {
            !completed.contains(layer.id())
                && layer
                    .dependencies()
                    .iter()
                    .all(|dependency| completed.contains(dependency))
        });
        let Some(layer) = next else {
            return Err(CommandError::internal(
                "Derived materialization layer dependencies are missing or cyclic",
            ));
        };
        completed.insert(layer.id());
        ordered.push(layer);
    }
    Ok(ordered)
}

#[cfg(test)]
#[path = "../../../../../tests/unit/import_materialization.rs"]
mod tests;
