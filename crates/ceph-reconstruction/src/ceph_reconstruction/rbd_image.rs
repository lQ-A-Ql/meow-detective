use ceph_wire::{CephWireError, RbdHeadImageLayout};
use thiserror::Error;

use super::{RbdEvidenceReader, RbdImageDescriptor, RbdObjectProvider, RbdReadError};

#[derive(Debug, Error)]
pub enum RbdImageError {
    #[error("RBD image {image_id} has an invalid head-image layout")]
    InvalidLayout {
        image_id: String,
        #[source]
        source: CephWireError,
    },
    #[error("RBD image {image_id} cannot be opened as a bounded head image")]
    Open {
        image_id: String,
        #[source]
        source: RbdReadError,
    },
}

pub fn build_rbd_head_layout(
    descriptor: &RbdImageDescriptor,
) -> Result<RbdHeadImageLayout, RbdImageError> {
    RbdHeadImageLayout::from_metadata(&descriptor.metadata).map_err(|source| {
        RbdImageError::InvalidLayout {
            image_id: descriptor.metadata.id.clone(),
            source,
        }
    })
}

pub fn open_rbd_head_image(
    descriptor: &RbdImageDescriptor,
    provider: Box<dyn RbdObjectProvider>,
) -> Result<RbdEvidenceReader, RbdImageError> {
    let layout = build_rbd_head_layout(descriptor)?;
    RbdEvidenceReader::new(provider, layout, descriptor.context.clone()).map_err(|source| {
        RbdImageError::Open {
            image_id: descriptor.metadata.id.clone(),
            source,
        }
    })
}

#[cfg(test)]
#[path = "../../tests/unit/ceph_reconstruction/rbd_image.rs"]
mod tests;
