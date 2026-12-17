//! Typed enumeration workspace lifecycle, batch writers, and source catalog merge.
mod catalog;
mod policy;
pub(crate) mod session;
#[cfg(feature = "test-support")]
pub(crate) mod test_fixtures;
mod writers;

pub use crate::directory_queue::{DirectoryQueueEntry, DirectoryQueueSpill};
pub use crate::repositories::ntfs_staging_paths::NtfsPathWriter;
pub use crate::repositories::ntfs_staging_repo::{NtfsStagingRepo, NTFS_STAGING_LAYOUT_VERSION};
pub use crate::repositories::staging_repo::{
    EnumerationCheckpoint, EnumerationCounts, StagingRepo,
};
pub use catalog::CatalogMerge;
pub use policy::{checkpoint_workspace, StagingConnectionPolicy};
pub use session::{StagingReadAccess, StagingSession, StagingTx, StagingWriteAccess};
pub use writers::{FileEntryWriter, MftFact, MftFactWriter, NtfsIndexFact, NtfsIndexWriter};
