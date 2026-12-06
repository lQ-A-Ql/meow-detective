use std::{path::Path, sync::Arc};

use evidence_block::BlockProvider;

use crate::{
    disk::OverlayDisk, CowDiskConfig, EmulationError, ParentIdentity, SourceVolumeMapping,
};

/// A session view routes edits to the same overlays exposed to the guest.
pub trait CowDiskView: Send + Sync {
    fn len(&self) -> u64;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn validate_read_scope(&self) -> Result<(), EmulationError>;
    fn read_exact_at(&self, offset: u64, buffer: &mut [u8]) -> Result<(), EmulationError>;
    fn write_all_at(&self, offset: u64, buffer: &[u8]) -> Result<(), EmulationError>;
    fn flush(&self) -> Result<(), EmulationError>;
    fn is_poisoned(&self) -> bool;
    fn invalidate(&self);
}

pub struct CowDisk {
    backing: Backing,
}

enum Backing {
    Overlay(Box<OverlayDisk>),
    View(Arc<dyn CowDiskView>),
}

impl CowDisk {
    pub fn create(
        path: &Path,
        parent: Arc<dyn BlockProvider>,
        identity: ParentIdentity,
        config: CowDiskConfig,
    ) -> Result<Self, EmulationError> {
        Ok(Self {
            backing: Backing::Overlay(Box::new(OverlayDisk::create(
                path, parent, identity, config,
            )?)),
        })
    }

    pub fn from_view(view: Arc<dyn CowDiskView>) -> Result<Self, EmulationError> {
        view.validate_read_scope()?;
        if view.is_empty() || !view.len().is_multiple_of(512) {
            return Err(EmulationError::ParentMismatch);
        }
        Ok(Self {
            backing: Backing::View(view),
        })
    }

    pub fn len(&self) -> u64 {
        match &self.backing {
            Backing::Overlay(disk) => disk.len(),
            Backing::View(view) => view.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn source_volume_mapping(&self) -> Option<SourceVolumeMapping> {
        match &self.backing {
            Backing::Overlay(disk) => disk.source_volume_mapping(),
            Backing::View(_) => None,
        }
    }

    pub fn evidence_partition_offset(&self, offset: u64) -> Result<u64, EmulationError> {
        match &self.backing {
            Backing::Overlay(disk) => disk.evidence_partition_offset(offset),
            Backing::View(_) => Ok(offset),
        }
    }

    pub fn read_exact_at(&self, offset: u64, buffer: &mut [u8]) -> Result<(), EmulationError> {
        match &self.backing {
            Backing::Overlay(disk) => disk.read_exact_at(offset, buffer),
            Backing::View(view) => view.read_exact_at(offset, buffer),
        }
    }

    pub fn validate_read_scope(&self) -> Result<(), EmulationError> {
        match &self.backing {
            Backing::Overlay(disk) => disk.validate_read_scope(),
            Backing::View(view) => view.validate_read_scope(),
        }
    }

    pub fn write_all_at(&self, offset: u64, buffer: &[u8]) -> Result<(), EmulationError> {
        match &self.backing {
            Backing::Overlay(disk) => disk.write_all_at(offset, buffer),
            Backing::View(view) => view.write_all_at(offset, buffer),
        }
    }

    pub fn flush(&self) -> Result<(), EmulationError> {
        match &self.backing {
            Backing::Overlay(disk) => disk.flush(),
            Backing::View(view) => view.flush(),
        }
    }

    pub fn is_poisoned(&self) -> bool {
        match &self.backing {
            Backing::Overlay(disk) => disk.is_poisoned(),
            Backing::View(view) => view.is_poisoned(),
        }
    }

    pub fn invalidate(&self) {
        match &self.backing {
            Backing::Overlay(disk) => disk.invalidate(),
            Backing::View(view) => view.invalidate(),
        }
    }
}
