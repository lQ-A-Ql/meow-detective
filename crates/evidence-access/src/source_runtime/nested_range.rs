use std::io::{self, Read, Seek, SeekFrom};
use std::path::PathBuf;

use domain::{structure::SourceRevisionRef, CaseId, DataSourceId, DataSourceKind, FileEntryId};
use evidence_core::{EvidenceReader, EvidenceReaderFactory, ReaderCapabilities, ReaderInfo};
use persistence_source::repositories::FileRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::NestedEvidenceRepo;
use persistence_sqlite::repositories::NestedRangeLocator;
use source_kernel::source_runtime::SourceReadScope;

use crate::digest_service::{digest_identity_snapshot, DigestTarget};
use crate::file_service::{read_file_bytes_for_case, SourceReadContext, SourceReadSession};

/// A fixed VHD stored as a file in a registered parent source.
pub struct NestedRangeFactory {
    pub case_root: PathBuf,
    pub case_id: CaseId,
    pub parent_id: DataSourceId,
    pub file_id: FileEntryId,
    pub revision: String,
    pub length: u64,
}

impl NestedRangeFactory {
    pub fn for_source(
        conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        case_root: &std::path::Path,
        case_id: &CaseId,
        source_id: &DataSourceId,
    ) -> io::Result<Self> {
        let locator = NestedEvidenceRepo::new(conn)
            .find_range(source_id)
            .map_err(io::Error::other)?
            .ok_or_else(|| io::Error::other(super::SourceInvalidated))?;
        Ok(Self::from_locator(case_root, case_id, &locator))
    }

    pub fn from_locator(
        case_root: &std::path::Path,
        case_id: &CaseId,
        locator: &NestedRangeLocator,
    ) -> Self {
        Self {
            case_root: case_root.to_path_buf(),
            case_id: case_id.clone(),
            parent_id: locator.parent_id.clone(),
            file_id: locator.file_id.clone(),
            revision: locator.revision.clone(),
            length: locator.length,
        }
    }

    fn open_case(
        &self,
    ) -> io::Result<(
        persistence_sqlite::CaseReadSession,
        SourceRevisionRef,
        Vec<PathBuf>,
    )> {
        let mut conn = persistence_sqlite::CaseReadSession::open(&self.case_root.join("app.db"))
            .map_err(io::Error::other)?;
        let (parent, paths) = conn
            .with_read_snapshot(|transaction| {
                self.read_parents(transaction)
                    .map_err(persistence_sqlite::DbError::Io)
            })
            .map_err(|error| match error {
                persistence_sqlite::DbError::Io(error) => error,
                error => io::Error::other(error),
            })?;
        Ok((conn, parent, paths))
    }

    fn read_parents(
        &self,
        transaction: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    ) -> io::Result<(SourceRevisionRef, Vec<PathBuf>)> {
        let repo = NestedEvidenceRepo::new(transaction);
        let mut parent = self.parent_id.clone();
        let mut file = self.file_id.clone();
        let mut revision = self.revision.clone();
        let mut parent_revision = None;
        let mut paths = Vec::new();
        for _ in 0..4 {
            let file_id = persistence_source::control::encode_source_scoped_id(&parent, &file.0);
            let current = digest_identity_snapshot(
                &transaction,
                &self.case_root,
                &self.case_id,
                &DigestTarget {
                    data_source_id: Some(&parent.0),
                    file_id: Some(&file_id),
                    partition_index: None,
                },
            )
            .map_err(io::Error::other)?;
            if current.revision != revision {
                return Err(io::Error::other(super::SourceInvalidated));
            }
            if parent_revision.is_none() {
                parent_revision = Some(current.capture.source.clone());
            }
            if DataSourceRepo::new(&transaction)
                .source_kind(&parent)
                .map_err(io::Error::other)?
                == DataSourceKind::LogicalDirectory
            {
                let source = source_kernel::source_db::open_ready_source_read_only_by_id(
                    &transaction,
                    &self.case_root,
                    &self.case_id,
                    &parent,
                )
                .map_err(io::Error::other)?;
                let scope = super::content::acquire_catalog_scope(
                    &transaction,
                    &self.case_root,
                    &current.capture.source,
                )
                .map_err(io::Error::other)?;
                let mut context = SourceReadContext::new_bound(
                    &source.connection,
                    &transaction,
                    &self.case_root,
                    scope,
                )
                .map_err(io::Error::other)?;
                paths.push(
                    crate::file_service::get_file_path_for_entry(&mut context, &file.0)
                        .map_err(io::Error::other)?,
                );
            }
            let Some(locator) = repo.find_range(&parent).map_err(io::Error::other)? else {
                return Ok((
                    parent_revision.expect("the first parent snapshot was verified"),
                    paths,
                ));
            };
            parent = locator.parent_id;
            file = locator.file_id;
            revision = locator.revision;
        }
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "nested evidence exceeds four levels",
        ))
    }

    pub fn open_bound_reader(&self) -> io::Result<(Box<dyn EvidenceReader>, SourceReadScope)> {
        let (case_conn, parent_revision, mut paths) = self.open_case()?;
        let mut scope =
            super::content::acquire_catalog_scope(&case_conn, &self.case_root, &parent_revision)
                .map_err(io::Error::other)?;
        if !paths.is_empty() {
            paths.extend(
                super::content::physical_backing_paths(
                    &case_conn,
                    &self.case_root,
                    &parent_revision,
                )
                .map_err(io::Error::other)?,
            );
            paths.sort();
            paths.dedup();
            scope = scope.with_backing_files(&paths)?;
        }
        let mut session = SourceReadSession::open_bound(&self.case_root, scope.clone())
            .map_err(io::Error::other)?;
        let physical_length = self.length.checked_add(512).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "nested VHD length overflow")
        })?;
        let entry = session
            .with_context(|context| {
                Ok(FileRepo::new(&context.source_connection()).find_by_id(&self.file_id)?)
            })
            .map_err(io::Error::other)?
            .filter(|entry| {
                entry.is_file()
                    && entry.data_source_id == self.parent_id
                    && entry.size == Some(physical_length)
            })
            .ok_or_else(|| io::Error::other(super::SourceInvalidated))?;
        let reader = ParentFileReader {
            session,
            file_id: entry.id,
            info: ReaderInfo {
                path: PathBuf::from(entry.path),
                size: physical_length,
                kind: "nested-fixed-vhd".into(),
            },
            position: 0,
        };
        let reader = evidence_core::reader::open_fixed_vhd_payload(Box::new(reader))?;
        self.validate_snapshot()?;
        scope.validate_full()?;
        Ok((scope.wrap(Box::new(reader))?, scope))
    }
}

impl EvidenceReaderFactory for NestedRangeFactory {
    fn open_reader(&self) -> io::Result<Box<dyn EvidenceReader>> {
        self.open_bound_reader().map(|(reader, _)| reader)
    }

    fn logical_size(&self) -> u64 {
        self.length
    }

    fn preferred_read_granularity(&self) -> usize {
        512
    }

    fn capabilities(&self) -> ReaderCapabilities {
        ReaderCapabilities::default()
    }

    fn validate_snapshot(&self) -> io::Result<()> {
        self.open_case().map(drop)
    }

    fn metadata_identity(&self) -> Option<&str> {
        Some(&self.revision)
    }
}

struct ParentFileReader {
    session: SourceReadSession,
    file_id: FileEntryId,
    info: ReaderInfo,
    position: u64,
}

impl Read for ParentFileReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let length = (buf.len() as u64)
            .min(self.info.size.saturating_sub(self.position))
            .min(1024 * 1024) as u32;
        if length == 0 {
            return Ok(0);
        }
        let bytes = self
            .session
            .with_context(|context| {
                read_file_bytes_for_case(context, &self.file_id, self.position, length)
            })
            .map_err(io::Error::other)?;
        if bytes.is_empty() || bytes.len() > length as usize {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "nested VHD range is incomplete",
            ));
        }
        buf[..bytes.len()].copy_from_slice(&bytes);
        self.position += bytes.len() as u64;
        Ok(bytes.len())
    }
}

impl Seek for ParentFileReader {
    fn seek(&mut self, origin: SeekFrom) -> io::Result<u64> {
        let next = match origin {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::Current(offset) => self.position.checked_add_signed(offset),
            SeekFrom::End(offset) => self.info.size.checked_add_signed(offset),
        };
        self.position = next.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "nested VHD seek outside address space",
            )
        })?;
        Ok(self.position)
    }
}

impl EvidenceReader for ParentFileReader {
    fn info(&self) -> &ReaderInfo {
        &self.info
    }
}
