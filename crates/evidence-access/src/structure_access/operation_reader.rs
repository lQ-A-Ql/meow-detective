use std::{
    collections::BTreeMap,
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::{
    BackingVersionRef, ByteRange, ReadDemand, ReadOperationNode, ReadOperationPlan,
    SourceRevisionRef,
};
use evidence_core::{EvidenceReader, ReaderInfo};
use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;

use super::{
    read_operations::selected::{PreparedReadPage, PreparedReadPlan},
    RegisteredBlockMapping, RegisteredMappingError,
};

mod execute;
pub(in crate::structure_access) mod trace;

type PageOutput = (Arc<Vec<u8>>, Option<(String, u64)>);

pub(super) struct OperationReader {
    connection: rusqlite::Connection,
    root: PathBuf,
    selected: PreparedReadPlan,
    demand: ReadDemand,
    info: ReaderInfo,
    position: u64,
    page_start: u64,
    page: Vec<u8>,
    scope: source_kernel::source_runtime::read_scope::SourceReadScope,
    page_permit: Option<source_kernel::resource_budget::ResourcePermit>,
    page_trace: Option<(String, u64)>,
    readers: BTreeMap<String, LeafReader>,
    fresh: bool,
    trace: trace::Trace,
}

struct LeafReader {
    backing: BackingVersionRef,
    reader: Box<dyn EvidenceReader>,
    _store: Arc<persistence_source::fjall::SourceStore>,
}

impl OperationReader {
    pub(super) fn open(
        connection: &rusqlite::Connection,
        root: &Path,
        demand: &ReadDemand,
        selected: PreparedReadPlan,
    ) -> Result<Self, RegisteredMappingError> {
        let source = &demand.source_revision;
        if selected.source != *source {
            return Err(RegisteredMappingError::Changed);
        }
        let (_, content) =
            SourceRevisionRepo::new(connection).current(&source.case_id, &source.source_id)?;
        let scope = super::acquire_registered_scope(connection, root, source)?;
        let control = persistence_sqlite::open_existing_case_read_only(&root.join("app.db"))?;
        Ok(Self {
            connection: control,
            root: root.into(),
            selected,
            demand: demand.clone(),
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
            page_trace: None,
            readers: BTreeMap::new(),
            fresh: false,
            trace: trace::Trace::new(demand.priority),
        })
    }

    fn load_page(
        &mut self,
        requested: usize,
        cancel: &AtomicBool,
        deadline: Option<u64>,
    ) -> io::Result<()> {
        evidence_core::reader::check_read_control(cancel, deadline)?;
        self.scope.validate_cached()?;
        self.page = Vec::new();
        self.page_permit = None;
        self.page_trace = None;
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
                .min(super::read_operations::NATIVE_OPERATION_PAGE_BYTES)
                .min(requested as u64),
        )
        .map_err(io::Error::other)?;
        let page = self
            .selected
            .page(&self.connection, &self.root, range, cancel)
            .map_err(mapping_io)?;
        self.trace.plan(&self.selected.plan, range)?;
        let (bytes, producer) = self.execute_page(&page, range, cancel, deadline)?;
        self.page = bytes.as_ref().clone();
        self.page_trace = producer;
        if self.page.len() as u64 != range.length() {
            return Err(invalid("native operation output is incomplete"));
        }
        self.scope.validate_cached()?;
        self.page_start = range.start();
        self.page_permit = Some(permit);
        Ok(())
    }

    fn execute_page(
        &mut self,
        page: &PreparedReadPage,
        range: ByteRange,
        cancel: &AtomicBool,
        deadline: Option<u64>,
    ) -> io::Result<PageOutput> {
        let entry = if let Some(expansion) = &page.expansion {
            let entry = self.trace.begin(
                &self.selected.plan.root_operation_id,
                range,
                "native-page",
                None,
                domain::structure::NativeReadTraceKind::Operation,
                None,
            )?;
            self.trace.expansion(expansion, &page.plan)?;
            entry
        } else {
            None
        };
        let mut executor = Executor {
            connection: &self.connection,
            root: &self.root,
            plan: &page.plan,
            mapping: &page.mapping,
            nodes: page
                .plan
                .operations
                .iter()
                .map(|node| (node.id.as_str(), node))
                .collect(),
            buffers: BTreeMap::new(),
            buffer_sequences: BTreeMap::new(),
            readers: &mut self.readers,
            dependencies: self.scope.dependencies(),
            used_bytes: 0,
            max_bytes: 32 * 1024 * 1024,
            depth: 0,
            cancel,
            deadline,
            fresh: self.fresh,
            trace: &mut self.trace,
        };
        let result = executor.evaluate(&page.plan.root_operation_id, range);
        let mut producer = executor
            .buffer_sequences
            .get(&(page.plan.root_operation_id.clone(), range))
            .map(|sequence| (page.plan.root_operation_id.clone(), *sequence));
        drop(executor);
        if page.expansion.is_some() {
            producer = self
                .trace
                .finish(
                    entry,
                    &result,
                    0,
                    None,
                    trace::TraceControl { cancel, deadline },
                )?
                .map(|sequence| (self.selected.plan.root_operation_id.clone(), sequence));
        }
        Ok((result?, producer))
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
        self.scope.validate_cached()?;
        if output.is_empty() || self.position >= self.info.size {
            return Ok(0);
        }
        let cached = !self.page.is_empty()
            && self.position >= self.page_start
            && self.position < self.page_start + self.page.len() as u64;
        if !cached {
            self.load_page(output.len(), cancel, deadline)?;
        }
        let start = (self.position - self.page_start) as usize;
        let length = output.len().min(self.page.len() - start);
        output[..length].copy_from_slice(&self.page[start..start + length]);
        if cached {
            if let Some((operation, sequence)) = &self.page_trace {
                self.trace.plan(
                    &self.selected.plan,
                    ByteRange::new(self.position, length as u64).map_err(io::Error::other)?,
                )?;
                if let Err(error) = self.trace.reuse_page(
                    operation,
                    *sequence,
                    self.position,
                    &output[..length],
                    trace::TraceControl { cancel, deadline },
                ) {
                    output[..length].fill(0);
                    return Err(error);
                }
            }
        }
        self.position += length as u64;
        if let Err(error) = self
            .scope
            .validate_cached()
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
        self.scope.validate_cached()?;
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
    fn bind_operation_trace(
        &mut self,
        sink: Arc<dyn evidence_core::reader::NativeReadTraceSink>,
    ) -> io::Result<bool> {
        let binding = sink.binding();
        if !self.page.is_empty()
            || binding.target_fingerprint != self.demand.target_fingerprint
            || self
                .demand
                .attempt
                .as_ref()
                .is_some_and(|attempt| attempt != &binding.attempt)
        {
            return Err(invalid(
                "native read trace differs from its demand or existing page",
            ));
        }
        self.trace
            .bind(sink, &self.scope, self.info.size, &self.selected.plan)
    }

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
        self.scope.validate_cached()
    }
    fn configure_fresh_read(&mut self) {
        self.fresh = true;
        self.page.clear();
        self.page_permit = None;
        self.page_trace = None;
        for opened in self.readers.values_mut() {
            opened.reader.configure_fresh_read();
        }
    }
}

struct Executor<'a> {
    connection: &'a rusqlite::Connection,
    root: &'a Path,
    plan: &'a ReadOperationPlan,
    mapping: &'a RegisteredBlockMapping,
    nodes: BTreeMap<&'a str, &'a ReadOperationNode>,
    buffers: BTreeMap<(String, ByteRange), std::sync::Arc<Vec<u8>>>,
    buffer_sequences: BTreeMap<(String, ByteRange), u64>,
    readers: &'a mut BTreeMap<String, LeafReader>,
    dependencies: &'a [SourceRevisionRef],
    used_bytes: usize,
    max_bytes: usize,
    depth: usize,
    cancel: &'a AtomicBool,
    deadline: Option<u64>,
    fresh: bool,
    trace: &'a mut trace::Trace,
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
fn mapping_io(error: RegisteredMappingError) -> io::Error {
    if let Some(resource) = source_kernel::resource_budget::ResourceError::find(&error) {
        return (*resource).into_io();
    }
    match error {
        RegisteredMappingError::Io(error) => error,
        RegisteredMappingError::Unsupported => io::Error::new(io::ErrorKind::Unsupported, error),
        error => io::Error::new(io::ErrorKind::InvalidData, error),
    }
}
