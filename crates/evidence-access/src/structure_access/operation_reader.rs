use std::{
    collections::BTreeMap,
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

use domain::structure::{ByteRange, ReadOperationNode, ReadOperationPlan, SourceRevisionRef};
use evidence_core::{EvidenceReader, ReaderInfo};
use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;

use super::{RegisteredBlockMapping, RegisteredMappingError};

mod execute;

pub(super) struct OperationReader {
    connection: rusqlite::Connection,
    root: PathBuf,
    source: SourceRevisionRef,
    info: ReaderInfo,
    position: u64,
    page_start: u64,
    page: Vec<u8>,
    scope: source_kernel::source_runtime::read_scope::SourceReadScope,
    page_permit: Option<source_kernel::resource_budget::ResourcePermit>,
    fresh: bool,
}

impl OperationReader {
    pub(super) fn open(
        connection: &rusqlite::Connection,
        root: &Path,
        source: &SourceRevisionRef,
    ) -> Result<Self, RegisteredMappingError> {
        let (_, content) =
            SourceRevisionRepo::new(connection).current(&source.case_id, &source.source_id)?;
        let scope = super::acquire_registered_scope(connection, root, source)?;
        let control = persistence_sqlite::open_existing_case_read_only(&root.join("app.db"))?;
        Ok(Self {
            connection: control,
            root: root.into(),
            source: source.clone(),
            info: ReaderInfo {
                path: PathBuf::from(format!("native-view://{}", source.source_id)),
                size: content.logical_size,
                kind: "Registered native block view".into(),
            },
            position: 0,
            page_start: 0,
            page: vec![],
            scope,
            page_permit: None,
            fresh: false,
        })
    }

    fn load_page(
        &mut self,
        requested: usize,
        cancel: &AtomicBool,
        deadline: Option<u64>,
    ) -> io::Result<()> {
        evidence_core::reader::check_read_control(cancel, deadline)?;
        self.scope.validate()?;
        self.page = Vec::new();
        self.page_permit = None;
        let permit = source_kernel::resource_budget::global_pool()
            .acquire(
                source_kernel::resource_budget::Resources {
                    bytes: 64 * 1024 * 1024,
                    ..Default::default()
                },
                None,
            )
            .map_err(source_kernel::resource_budget::ResourceError::into_io)?;
        let range = ByteRange::new(
            self.position,
            (self.info.size - self.position)
                .min(256 * 1024)
                .min(requested as u64),
        )
        .map_err(io::Error::other)?;
        let mapping =
            super::plan_registered_block_mapping(&self.connection, &self.source, range, cancel)
                .map_err(mapping_io)?;
        let plan =
            super::read_operations::project_mapping(&self.connection, &self.root, &mapping, cancel)
                .map_err(mapping_io)?;
        let mut executor = Executor {
            connection: &self.connection,
            root: &self.root,
            plan: &plan,
            mapping: &mapping,
            nodes: plan
                .operations
                .iter()
                .map(|node| (node.id.as_str(), node))
                .collect(),
            buffers: BTreeMap::new(),
            readers: BTreeMap::new(),
            used_bytes: 0,
            max_bytes: 32 * 1024 * 1024,
            depth: 0,
            cancel,
            deadline,
            fresh: self.fresh,
        };
        self.page = executor
            .evaluate(&plan.root_operation_id, range)?
            .as_ref()
            .clone();
        if self.page.len() as u64 != range.length() {
            return Err(invalid("native operation output is incomplete"));
        }
        self.scope.validate()?;
        self.page_start = range.start();
        self.page_permit = Some(permit);
        Ok(())
    }
}

impl Read for OperationReader {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        self.read_with_control(output, &AtomicBool::new(false), None)
    }
}

impl OperationReader {
    fn read_controlled(
        &mut self,
        output: &mut [u8],
        cancel: &AtomicBool,
        deadline: Option<u64>,
    ) -> io::Result<usize> {
        evidence_core::reader::check_read_control(cancel, deadline)?;
        self.scope.validate()?;
        if output.is_empty() || self.position >= self.info.size {
            return Ok(0);
        }
        if self.page.is_empty()
            || self.position < self.page_start
            || self.position >= self.page_start + self.page.len() as u64
        {
            self.load_page(output.len(), cancel, deadline)?;
        }
        let start = (self.position - self.page_start) as usize;
        let length = output.len().min(self.page.len() - start);
        output[..length].copy_from_slice(&self.page[start..start + length]);
        self.position += length as u64;
        if let Err(error) = self
            .scope
            .validate()
            .and_then(|_| evidence_core::reader::check_read_control(cancel, deadline))
        {
            output[..length].fill(0);
            return Err(error);
        }
        Ok(length)
    }
}

impl Seek for OperationReader {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.scope.validate()?;
        let next = match position {
            SeekFrom::Start(value) => i128::from(value),
            SeekFrom::Current(value) => i128::from(self.position) + i128::from(value),
            SeekFrom::End(value) => i128::from(self.info.size) + i128::from(value),
        };
        self.position =
            u64::try_from(next).map_err(|_| invalid("native view seek is outside u64"))?;
        Ok(self.position)
    }
}

impl EvidenceReader for OperationReader {
    fn read_with_control(
        &mut self,
        output: &mut [u8],
        cancel: &AtomicBool,
        deadline_unix_ms: Option<u64>,
    ) -> io::Result<usize> {
        self.read_controlled(output, cancel, deadline_unix_ms)
    }
    fn info(&self) -> &ReaderInfo {
        &self.info
    }
    fn validate_read_scope(&self) -> io::Result<()> {
        self.scope.validate()
    }
    fn configure_fresh_read(&mut self) {
        self.fresh = true;
        self.page.clear();
        self.page_permit = None;
    }
}

struct Executor<'a> {
    connection: &'a rusqlite::Connection,
    root: &'a Path,
    plan: &'a ReadOperationPlan,
    mapping: &'a RegisteredBlockMapping,
    nodes: BTreeMap<&'a str, &'a ReadOperationNode>,
    buffers: BTreeMap<(String, ByteRange), std::sync::Arc<Vec<u8>>>,
    readers: BTreeMap<
        String,
        (
            domain::structure::BackingVersionRef,
            Box<dyn EvidenceReader>,
        ),
    >,
    used_bytes: usize,
    max_bytes: usize,
    depth: usize,
    cancel: &'a AtomicBool,
    deadline: Option<u64>,
    fresh: bool,
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
fn mapping_io(error: RegisteredMappingError) -> io::Error {
    match error {
        RegisteredMappingError::Io(error) => error,
        RegisteredMappingError::Limit => io::Error::new(io::ErrorKind::OutOfMemory, error),
        RegisteredMappingError::Unsupported => io::Error::new(io::ErrorKind::Unsupported, error),
        error => io::Error::new(io::ErrorKind::InvalidData, error),
    }
}
