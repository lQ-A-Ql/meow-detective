use std::collections::{BTreeMap, HashMap};

use super::CephMetadataError;
use ceph_wire::{
    decode_bluefs_transaction, inspect_bluefs_transaction, BluefsFnode, BluefsFnodeDelta,
    BluefsOperation, BluefsSuper,
};

use super::ceph_bluefs_file_reader::{allocated_bytes, BluefsExtentReader, LogExtentIndex};

const BLUEFS_MAX_REPLAY_BYTES: u64 = 64 * 1024 * 1024;
const BLUEFS_MAX_REPLAY_BLOCK_SIZE: u32 = 1024 * 1024;
const BLUEFS_MAX_REPLAY_TRANSACTIONS: usize = 1_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BluefsReplaySnapshot {
    pub transaction_count: u32,
    pub first_sequence: u64,
    pub final_sequence: u64,
    pub logical_bytes: u64,
    pub stop_reason: String,
    pub directories: Vec<String>,
    pub files: Vec<BluefsReplayFile>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BluefsReplayFile {
    pub path: String,
    pub inode: u64,
    pub fnode: BluefsFnode,
}

pub fn replay_bluefs_log(
    reader: &mut BluefsExtentReader<'_>,
    superblock: &BluefsSuper,
) -> Result<BluefsReplaySnapshot, CephMetadataError> {
    validate_replay_superblock(superblock)?;
    let log_extents = reader.prepare_log_extents(&superblock.log_fnode.extents)?;
    let mut state = ReplayState::new(superblock.log_fnode.clone(), log_extents);
    let mut logical_offset = 0u64;
    let mut first_sequence = None;
    let mut transaction_count = 0usize;
    let stop_reason;

    loop {
        if transaction_count >= BLUEFS_MAX_REPLAY_TRANSACTIONS {
            return Err(replay_error("BlueFS replay transaction limit exceeded"));
        }
        if logical_offset >= BLUEFS_MAX_REPLAY_BYTES {
            return Err(replay_error("BlueFS replay byte limit exceeded"));
        }
        let (transaction, aligned_length) = match read_next_replay_transaction(
            reader,
            &state,
            superblock,
            logical_offset,
            transaction_count,
        )? {
            ReplayStep::Transaction {
                transaction,
                aligned_length,
            } => (transaction, aligned_length),
            ReplayStep::Stop(reason) => {
                stop_reason = reason.to_string();
                break;
            }
        };
        first_sequence.get_or_insert(transaction.sequence);
        let outcome =
            state.apply_transaction(reader, &transaction.operations, transaction.sequence)?;
        transaction_count += 1;
        state.final_sequence = outcome.completion_sequence;

        let next_offset = outcome
            .jump_offset
            .unwrap_or_else(|| logical_offset + aligned_length);
        validate_next_offset(logical_offset, next_offset, superblock.block_size)?;
        logical_offset = next_offset;
    }

    state.finish(
        transaction_count,
        first_sequence.ok_or_else(|| replay_error("BlueFS replay produced no transactions"))?,
        logical_offset,
        stop_reason,
    )
}

enum ReplayStep {
    Transaction {
        transaction: ceph_wire::BluefsTransaction,
        aligned_length: u64,
    },
    Stop(&'static str),
}

fn read_next_replay_transaction(
    reader: &mut BluefsExtentReader<'_>,
    state: &ReplayState,
    superblock: &BluefsSuper,
    logical_offset: u64,
    transaction_count: usize,
) -> Result<ReplayStep, CephMetadataError> {
    let first_block = match reader.read_indexed_allocated_range(
        &state.log_extents,
        logical_offset,
        u64::from(superblock.block_size),
    )? {
        Some(bytes) => bytes,
        None if transaction_count > 0 => return Ok(ReplayStep::Stop("extentEnd")),
        None => return Err(replay_error("BlueFS log has no readable first transaction")),
    };
    let prefix = match inspect_bluefs_transaction(&first_block) {
        Ok(prefix) => prefix,
        Err(_) if transaction_count > 0 => return Ok(ReplayStep::Stop("invalidTail")),
        Err(error) => return Err(CephMetadataError::from(error)),
    };
    if prefix.uuid != superblock.uuid {
        if transaction_count > 0 {
            return Ok(ReplayStep::Stop("uuidMismatchTail"));
        }
        return Err(replay_error(
            "BlueFS first transaction UUID does not match the superblock",
        ));
    }
    if let Err(error) = state.validate_sequence(prefix.sequence) {
        if transaction_count > 0 {
            return Ok(ReplayStep::Stop("sequenceMismatchTail"));
        }
        return Err(error);
    }
    let encoded_length = u64::try_from(prefix.encoded_length)
        .map_err(|_| replay_error("BlueFS transaction length does not fit u64"))?;
    let aligned_length = align_up(encoded_length, u64::from(superblock.block_size))?;
    if logical_offset
        .checked_add(aligned_length)
        .is_none_or(|end| end > BLUEFS_MAX_REPLAY_BYTES)
    {
        return Err(replay_error("BlueFS transaction exceeds replay byte limit"));
    }
    let mut encoded = first_block;
    reader.extend_indexed_allocated_range(
        &state.log_extents,
        logical_offset,
        aligned_length,
        &mut encoded,
    )?;
    if encoded.len() < prefix.encoded_length {
        if transaction_count > 0 {
            return Ok(ReplayStep::Stop("truncatedTail"));
        }
        return Err(replay_error(
            "BlueFS transaction is truncated across log extents",
        ));
    }
    let Some(transaction) =
        decode_replay_transaction(&encoded, prefix.encoded_length, transaction_count)?
    else {
        return Ok(ReplayStep::Stop("invalidTail"));
    };
    Ok(ReplayStep::Transaction {
        transaction,
        aligned_length,
    })
}

fn decode_replay_transaction(
    encoded: &[u8],
    encoded_length: usize,
    transaction_count: usize,
) -> Result<Option<ceph_wire::BluefsTransaction>, CephMetadataError> {
    match decode_bluefs_transaction(&encoded[..encoded_length]) {
        Ok(transaction) => Ok(Some(transaction)),
        Err(_) if transaction_count > 0 => Ok(None),
        Err(error) => Err(CephMetadataError::from(error)),
    }
}

fn validate_next_offset(current: u64, next: u64, block_size: u32) -> Result<(), CephMetadataError> {
    if next <= current
        || !next.is_multiple_of(u64::from(block_size))
        || next > BLUEFS_MAX_REPLAY_BYTES
    {
        return Err(replay_error("BlueFS replay jump offset is invalid"));
    }
    Ok(())
}

fn validate_replay_superblock(superblock: &BluefsSuper) -> Result<(), CephMetadataError> {
    if superblock.block_size == 0 || !superblock.block_size.is_power_of_two() {
        return Err(replay_error(
            "BlueFS replay requires a power-of-two block size",
        ));
    }
    if superblock.block_size > BLUEFS_MAX_REPLAY_BLOCK_SIZE {
        return Err(replay_error("BlueFS replay block size exceeds the limit"));
    }
    if superblock.log_fnode.extents.is_empty() {
        return Err(replay_error(
            "BlueFS replay requires at least one log extent",
        ));
    }
    Ok(())
}

struct ReplayFileState {
    fnode: BluefsFnode,
    allocated_bytes: u64,
}

struct ReplayState {
    directories: BTreeMap<String, BTreeMap<String, u64>>,
    files: BTreeMap<u64, ReplayFileState>,
    link_counts: HashMap<u64, usize>,
    log_extents: LogExtentIndex,
    final_sequence: u64,
}

struct TransactionOutcome {
    completion_sequence: u64,
    jump_offset: Option<u64>,
}

impl ReplayState {
    fn new(log_fnode: BluefsFnode, log_extents: LogExtentIndex) -> Self {
        let allocated_bytes = log_extents.allocated_bytes();
        Self {
            directories: BTreeMap::new(),
            files: BTreeMap::from([(
                1,
                ReplayFileState {
                    fnode: log_fnode,
                    allocated_bytes,
                },
            )]),
            link_counts: HashMap::new(),
            log_extents,
            final_sequence: 0,
        }
    }

    fn validate_sequence(&self, sequence: u64) -> Result<(), CephMetadataError> {
        let expected = self
            .final_sequence
            .checked_add(1)
            .ok_or_else(|| replay_error("BlueFS transaction sequence overflow"))?;
        if sequence != expected {
            return Err(replay_error(format!(
                "BlueFS transaction sequence {sequence} does not match expected {expected}"
            )));
        }
        Ok(())
    }

    fn apply_transaction(
        &mut self,
        reader: &BluefsExtentReader<'_>,
        operations: &[BluefsOperation],
        sequence: u64,
    ) -> Result<TransactionOutcome, CephMetadataError> {
        let mut completion_sequence = sequence;
        let mut jump_sequence_floor = self.final_sequence;
        let mut jump_offset = None;
        for operation in operations {
            match operation {
                BluefsOperation::Init => {
                    if sequence != 1 {
                        return Err(replay_error("BlueFS INIT operation must be in sequence 1"));
                    }
                }
                BluefsOperation::AllocAdd { .. } | BluefsOperation::AllocRemove { .. } => {}
                BluefsOperation::DirectoryCreate { directory } => {
                    if self
                        .directories
                        .insert(directory.clone(), BTreeMap::new())
                        .is_some()
                    {
                        return Err(replay_error("BlueFS directory was created twice"));
                    }
                }
                BluefsOperation::DirectoryRemove { directory } => {
                    let entries = self.directories.get(directory).ok_or_else(|| {
                        replay_error("BlueFS directory removal target is missing")
                    })?;
                    if !entries.is_empty() {
                        return Err(replay_error("BlueFS cannot remove a non-empty directory"));
                    }
                    self.directories.remove(directory);
                }
                BluefsOperation::DirectoryLink {
                    directory,
                    file_name,
                    inode,
                } => self.link(directory, file_name, *inode)?,
                BluefsOperation::DirectoryUnlink {
                    directory,
                    file_name,
                } => self.unlink(directory, file_name)?,
                BluefsOperation::FileUpdate { fnode } => self.apply_file_update(reader, fnode)?,
                BluefsOperation::FileUpdateIncremental { delta } => {
                    self.apply_file_update_incremental(reader, delta)?;
                }
                BluefsOperation::FileRemove { inode } => {
                    if self.link_counts.contains_key(inode) {
                        return Err(replay_error("BlueFS cannot remove a linked file"));
                    }
                    self.files
                        .remove(inode)
                        .ok_or_else(|| replay_error("BlueFS file removal target is missing"))?;
                }
                BluefsOperation::Jump {
                    next_sequence,
                    offset,
                } => {
                    completion_sequence =
                        validate_jump_sequence(*next_sequence, &mut jump_sequence_floor)?;
                    jump_offset = Some(*offset);
                }
                BluefsOperation::JumpSequence { next_sequence } => {
                    completion_sequence =
                        validate_jump_sequence(*next_sequence, &mut jump_sequence_floor)?;
                }
            }
        }
        Ok(TransactionOutcome {
            completion_sequence,
            jump_offset,
        })
    }

    fn apply_file_update(
        &mut self,
        reader: &BluefsExtentReader<'_>,
        fnode: &BluefsFnode,
    ) -> Result<(), CephMetadataError> {
        let allocated_bytes = if fnode.ino == 1 {
            self.log_extents = reader.prepare_log_extents(&fnode.extents)?;
            self.log_extents.allocated_bytes()
        } else {
            allocated_bytes(&fnode.extents)?
        };
        self.files.insert(
            fnode.ino,
            ReplayFileState {
                fnode: fnode.clone(),
                allocated_bytes,
            },
        );
        Ok(())
    }

    fn apply_file_update_incremental(
        &mut self,
        reader: &BluefsExtentReader<'_>,
        delta: &BluefsFnodeDelta,
    ) -> Result<(), CephMetadataError> {
        let file = self
            .files
            .get_mut(&delta.inode)
            .ok_or_else(|| replay_error("BlueFS fnode delta target is missing"))?;
        if delta.offset != file.allocated_bytes && !delta.extents.is_empty() {
            return Err(replay_error(
                "BlueFS fnode delta extents do not append at allocated end",
            ));
        }
        let added_bytes = if delta.inode == 1 && !delta.extents.is_empty() {
            reader.append_log_extents(&mut self.log_extents, &delta.extents)?;
            self.log_extents
                .allocated_bytes()
                .checked_sub(file.allocated_bytes)
                .ok_or_else(|| replay_error("BlueFS log allocated length underflow"))?
        } else {
            allocated_bytes(&delta.extents)?
        };
        file.allocated_bytes = file
            .allocated_bytes
            .checked_add(added_bytes)
            .ok_or_else(|| replay_error("BlueFS allocated length overflow"))?;
        file.fnode.size = delta.size;
        file.fnode.mtime = delta.mtime;
        file.fnode.extents.extend(delta.extents.iter().cloned());
        file.fnode.encoding = delta.encoding;
        file.fnode.content_size = delta.content_size;
        Ok(())
    }

    fn link(
        &mut self,
        directory: &str,
        file_name: &str,
        inode: u64,
    ) -> Result<(), CephMetadataError> {
        if inode == 0 || !self.files.contains_key(&inode) {
            return Err(replay_error(
                "BlueFS directory link references a missing inode",
            ));
        }
        let entries = self
            .directories
            .get_mut(directory)
            .ok_or_else(|| replay_error("BlueFS directory link parent is missing"))?;
        if entries.insert(file_name.to_string(), inode).is_some() {
            return Err(replay_error("BlueFS directory link already exists"));
        }
        *self.link_counts.entry(inode).or_insert(0) += 1;
        Ok(())
    }

    fn unlink(&mut self, directory: &str, file_name: &str) -> Result<(), CephMetadataError> {
        let entries = self
            .directories
            .get_mut(directory)
            .ok_or_else(|| replay_error("BlueFS unlink parent directory is missing"))?;
        let inode = entries
            .remove(file_name)
            .ok_or_else(|| replay_error("BlueFS unlink target is missing"))?;
        if let Some(count) = self.link_counts.get_mut(&inode) {
            *count -= 1;
            if *count == 0 {
                self.link_counts.remove(&inode);
            }
        }
        Ok(())
    }

    fn finish(
        self,
        transaction_count: usize,
        first_sequence: u64,
        logical_bytes: u64,
        stop_reason: String,
    ) -> Result<BluefsReplaySnapshot, CephMetadataError> {
        for inode in self.files.keys().copied().filter(|inode| *inode > 1) {
            if !self.link_counts.contains_key(&inode) {
                return Err(replay_error("BlueFS replay left an unlinked visible file"));
            }
        }
        let mut files = Vec::new();
        for (directory, entries) in &self.directories {
            for (file_name, inode) in entries {
                let file = self
                    .files
                    .get(inode)
                    .ok_or_else(|| replay_error("BlueFS snapshot link target is missing"))?;
                files.push(BluefsReplayFile {
                    path: format!("{directory}/{file_name}"),
                    inode: *inode,
                    fnode: file.fnode.clone(),
                });
            }
        }
        files.sort_by(|left, right| {
            left.path
                .cmp(&right.path)
                .then(left.inode.cmp(&right.inode))
        });
        Ok(BluefsReplaySnapshot {
            transaction_count: transaction_count as u32,
            first_sequence,
            final_sequence: self.final_sequence,
            logical_bytes,
            stop_reason,
            directories: self.directories.into_keys().collect(),
            files,
        })
    }
}

fn validate_jump_sequence(
    next_sequence: u64,
    jump_sequence_floor: &mut u64,
) -> Result<u64, CephMetadataError> {
    if next_sequence <= *jump_sequence_floor {
        return Err(replay_error("BlueFS jump sequence does not move forward"));
    }
    *jump_sequence_floor = next_sequence - 1;
    Ok(next_sequence)
}

fn align_up(value: u64, alignment: u64) -> Result<u64, CephMetadataError> {
    value
        .checked_add(alignment - 1)
        .map(|adjusted| adjusted & !(alignment - 1))
        .ok_or_else(|| replay_error("BlueFS transaction alignment overflow"))
}

fn replay_error(reason: impl Into<String>) -> CephMetadataError {
    CephMetadataError::invalid_metadata(format!(
        "BlueFS metadata log replay failed: {}",
        reason.into()
    ))
}

#[cfg(test)]
#[path = "../../tests/unit/import_pipeline/ceph_bluefs_replay.rs"]
mod tests;
