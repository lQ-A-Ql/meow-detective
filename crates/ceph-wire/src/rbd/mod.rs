mod metadata;
mod striping;

pub const RBD_HEAD_SNAP_HEX: &str = "fffffffffffffffe";

pub use metadata::RbdImageMetadata;
pub use striping::{format_rbd_data_object_name, RbdHeadImageLayout, RbdReadPlan};
