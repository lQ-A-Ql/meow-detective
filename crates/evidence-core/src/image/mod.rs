mod iso9660;
mod local_disk;
mod raw_reader;

/// Recognize the container even when the optional sparse decoder is absent.
pub const ANDROID_SPARSE_MAGIC: u32 = 0xed26_ff3a;

pub use iso9660::Iso9660Reader;
pub use local_disk::{list_local_disks, LocalDiskInfo, LocalDiskReader};
pub use raw_reader::{RawImageOpenPlan, RawImageReader};
