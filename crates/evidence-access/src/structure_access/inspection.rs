//! Open image readers and inspect bounded journal snapshots. Keep the snapshot
//! used for analysis available to recovery callers for hashing and provenance.
use std::{io, path::Path};

use evidence_core::EvidenceReader;
use fs_ext4::journal::{self, DeletedInodeCandidate, JournalError, JournalScan};
use fs_xfs::log::{self, XfsLogAnalysis, XfsLogError, XfsLogSnapshot, XfsLogState};
#[cfg(feature = "android")]
use image_android::{AndroidSparseReader, SparseImageError};

pub fn open_e01_reader(path: &Path) -> io::Result<Box<dyn EvidenceReader>> {
    Ok(Box::new(image_e01::E01Reader::open(path)?))
}

#[cfg(feature = "android")]
pub fn open_sparse_reader(path: &Path) -> Result<Box<dyn EvidenceReader>, SparseImageError> {
    Ok(Box::new(AndroidSparseReader::open(path)?))
}

#[cfg(feature = "android")]
pub fn sparse_logical_size(path: &Path) -> Result<u64, SparseImageError> {
    Ok(AndroidSparseReader::open(path)?.logical_size())
}

pub struct Ext4RecoverySnapshot {
    pub journal: Vec<u8>,
    pub scan: JournalScan,
    pub candidates: Vec<DeletedInodeCandidate>,
}

pub fn inspect_ext4_recovery(
    fs: &fs_ext4::Ext4Reader,
) -> Result<Ext4RecoverySnapshot, JournalError> {
    const MAX_BYTES: usize = 128 * 1024 * 1024;
    let journal = fs.read_internal_journal(MAX_BYTES)?;
    let scan = journal::parse_journal(&journal)?;
    let candidates = journal::recover_deleted_inodes(fs, &journal)?;
    Ok(Ext4RecoverySnapshot {
        journal,
        scan,
        candidates,
    })
}

fn xfs_snapshot(fs: &fs_xfs::XfsReader) -> Result<XfsLogSnapshot, XfsLogError> {
    fs.read_internal_log_snapshot(log::XFS_LOG_MAX_SNAPSHOT_BYTES)
}

pub fn inspect_xfs_recovery(
    fs: &fs_xfs::XfsReader,
) -> Result<(XfsLogSnapshot, XfsLogAnalysis), XfsLogError> {
    let snapshot = xfs_snapshot(fs)?;
    let analysis = log::analyze_log_snapshot(&snapshot, log::XfsLogParseLimits::default())?;
    Ok((snapshot, analysis))
}

pub fn assess_xfs_log(fs: &fs_xfs::XfsReader) -> Result<XfsLogState, XfsLogError> {
    Ok(log::assess_log_state(&xfs_snapshot(fs)?))
}

pub enum XfsForensicReplayOutcome {
    Clean,
    Replayed(fs_xfs::XfsLogClearPlan),
    Unavailable(String),
}

pub fn plan_xfs_forensic_replay(fs: &fs_xfs::XfsReader) -> XfsForensicReplayOutcome {
    match fs.plan_log_repair() {
        Ok(None) => XfsForensicReplayOutcome::Clean,
        Ok(Some(plan)) => XfsForensicReplayOutcome::Replayed(plan),
        Err(error) => XfsForensicReplayOutcome::Unavailable(error.to_string()),
    }
}
