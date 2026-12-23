use super::super::{Error, NativeRecord, Result};
use domain::evidence_lineage::{EvidenceKind, EvidenceRef, ExecutionEvidenceLink};
use persistence_sqlite::repositories::{ArchiveRegistrationInput, VerifiedArchiveRecords};
use persistence_sqlite::DbError;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    cell::RefCell,
    fs::File,
    io::{BufReader, BufWriter, Read, Seek, Write},
    path::Path,
};

const MAX_ROW_BYTES: usize = persistence_sqlite::repositories::MAX_LINEAGE_PAGE_BYTES as usize;
const BUFFER_BYTES: usize = 64 * 1024;

#[derive(Deserialize)]
struct PreparedRow {
    execution: ExecutionEvidenceLink,
    subject: EvidenceRef,
    fixed_inputs: Vec<EvidenceRef>,
    historical_parents: Vec<bool>,
}

#[derive(Serialize)]
struct RowRef<'a> {
    execution: &'a ExecutionEvidenceLink,
    subject: &'a EvidenceRef,
    fixed_inputs: &'a [EvidenceRef],
    historical_parents: &'a [bool],
}

pub(super) struct RegistrationWriter {
    file: BufWriter<File>,
    digest: Sha256,
    count: u64,
    bytes: u64,
    row: Vec<u8>,
}

impl RegistrationWriter {
    pub(super) fn open(root: &Path) -> Result<Self> {
        Ok(Self {
            file: BufWriter::with_capacity(
                BUFFER_BYTES,
                tempfile::tempfile_in(root).map_err(DbError::Io)?,
            ),
            digest: Sha256::new(),
            count: 0,
            bytes: 0,
            row: Vec::new(),
        })
    }

    pub(super) fn push(
        &mut self,
        record: &NativeRecord,
        published_parent: &mut dyn FnMut(&EvidenceRef) -> Result<bool>,
    ) -> Result<()> {
        let definition = record.version.definition();
        if !matches!(
            definition.subject.kind(),
            EvidenceKind::Artifact | EvidenceKind::Timeline
        ) {
            return Err(Error::Binding("processing archive evidence"));
        }
        let generation = record.execution.verification().receipt().generation();
        let historical_parents = definition
            .fixed_inputs
            .iter()
            .map(|parent| {
                if parent.kind() == EvidenceKind::File && parent.generation() == Some(generation) {
                    published_parent(parent)
                } else {
                    Ok(false)
                }
            })
            .collect::<Result<Vec<_>>>()?;
        self.row.clear();
        serde_json::to_writer(
            &mut self.row,
            &RowRef {
                execution: &record.execution,
                subject: &definition.subject,
                fixed_inputs: &definition.fixed_inputs,
                historical_parents: &historical_parents,
            },
        )?;
        if self.row.len() > MAX_ROW_BYTES {
            return Err(Error::Limit("archive registration row"));
        }
        let length = (self.row.len() as u32).to_le_bytes();
        self.file.write_all(&length).map_err(DbError::Io)?;
        self.file.write_all(&self.row).map_err(DbError::Io)?;
        self.digest.update(length);
        self.digest.update(&self.row);
        self.count += 1;
        self.bytes += (length.len() + self.row.len()) as u64;
        Ok(())
    }

    pub(super) fn finish(mut self, expected: u64) -> Result<Box<dyn VerifiedArchiveRecords>> {
        if self.count != expected {
            return Err(Error::Conflict("archive registration count"));
        }
        self.file.flush().map_err(DbError::Io)?;
        let file = self
            .file
            .into_inner()
            .map_err(|error| DbError::Io(error.into_error()))?;
        Ok(Box::new(VerifiedRegistration {
            file: RefCell::new(file),
            count: self.count,
            bytes: self.bytes,
            digest: self.digest.finalize().into(),
        }))
    }
}

struct VerifiedRegistration {
    file: RefCell<File>,
    digest: [u8; 32],
    count: u64,
    bytes: u64,
}

impl VerifiedArchiveRecords for VerifiedRegistration {
    fn visit(
        &self,
        visit: &mut dyn FnMut(ArchiveRegistrationInput<'_>) -> Result<()>,
    ) -> Result<()> {
        let mut file = self.file.borrow_mut();
        file.rewind().map_err(DbError::Io)?;
        let mut reader = BufReader::with_capacity(BUFFER_BYTES, &mut *file);
        let mut digest = Sha256::new();
        let mut row = Vec::new();
        for _ in 0..self.count {
            let mut size = [0; 4];
            reader.read_exact(&mut size).map_err(DbError::Io)?;
            let length = u32::from_le_bytes(size) as usize;
            if length == 0 || length > MAX_ROW_BYTES {
                return Err(Error::Conflict("archive registration row"));
            }
            row.resize(length, 0);
            reader.read_exact(&mut row).map_err(DbError::Io)?;
            digest.update(size);
            digest.update(&row);
            let row: PreparedRow = serde_json::from_slice(&row)?;
            visit(ArchiveRegistrationInput {
                execution: &row.execution,
                subject: &row.subject,
                fixed_inputs: &row.fixed_inputs,
                historical_parents: &row.historical_parents,
            })?;
        }
        let observed: [u8; 32] = digest.finalize().into();
        if observed != self.digest || reader.read(&mut [0]).map_err(DbError::Io)? != 0 {
            return Err(Error::Conflict("archive registration spill"));
        }
        tracing::trace!(target: "meow_import_postprocess", stage = "lineageArchiveRegistrationInputs",
            facts = self.count, bytes = self.bytes, "replayed verified archive registration inputs");
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/lineage_archive_registration_spill.rs"]
mod tests;
