use std::{cell::RefCell, collections::HashMap};

use domain::FileEntryId;
use persistence_source::SourceReadAccess;
use serde_json::Value;

use crate::file_service::source_read::bounded_cache::BoundedCache;
use crate::file_service::source_read::cache_limits::DESCRIPTOR_CACHE_BYTES;
use crate::file_service::source_read::cache_limits::MAX_BOUND_HEADER_DESCRIPTOR_CACHE_ENTRIES;
use crate::file_service::FileServiceError;

use super::api::{read_file_bytes_for_case, read_file_bytes_for_descriptor_with_context};
use crate::file_service::viewer::{PreviewDescriptor, PreviewReadContext};

pub fn read_file_header_by_id(
    conn: &(impl SourceReadAccess + ?Sized),
    file_id: &FileEntryId,
    max_bytes: usize,
) -> Result<Vec<u8>, FileServiceError> {
    read_header_chunks(max_bytes, |offset, length| {
        read_file_bytes_for_case(conn, file_id, offset, length)
    })
}

pub(crate) fn read_file_header_with_context<C>(
    context: &mut C,
    file_id: &FileEntryId,
    max_bytes: usize,
) -> Result<Vec<u8>, FileServiceError>
where
    C: PreviewReadContext,
{
    read_header_chunks(max_bytes, |offset, length| {
        read_file_bytes_for_case(&mut *context, file_id, offset, length)
    })
}

pub(crate) fn read_file_header_for_descriptor_with_context<C>(
    context: &mut C,
    descriptor: &PreviewDescriptor,
    max_bytes: usize,
) -> Result<Vec<u8>, FileServiceError>
where
    C: PreviewReadContext,
{
    read_header_chunks(max_bytes, |offset, length| {
        read_file_bytes_for_descriptor_with_context(context, descriptor, offset, length)
    })
}

pub struct FileHeaderReadCache {
    case_id: String,
    bound: Option<(
        domain::DataSourceId,
        crate::file_service::BoundEvidenceReaderResolver,
    )>,
    pub(crate) descriptors: RefCell<BoundedCache<String, Value>>,
    scopes: RefCell<HashMap<String, source_kernel::source_runtime::read_scope::SourceReadScope>>,
}

impl FileHeaderReadCache {
    pub fn new(case_id: impl Into<String>) -> Self {
        Self {
            case_id: case_id.into(),
            bound: None,
            descriptors: RefCell::new(BoundedCache::new(
                MAX_BOUND_HEADER_DESCRIPTOR_CACHE_ENTRIES,
                DESCRIPTOR_CACHE_BYTES,
            )),
            scopes: RefCell::new(HashMap::new()),
        }
    }

    pub fn with_bound_readers(
        case_id: impl Into<String>,
        source_id: domain::DataSourceId,
        resolver: crate::file_service::BoundEvidenceReaderResolver,
    ) -> Self {
        Self {
            case_id: case_id.into(),
            bound: Some((source_id, resolver)),
            descriptors: RefCell::new(BoundedCache::new(
                MAX_BOUND_HEADER_DESCRIPTOR_CACHE_ENTRIES,
                DESCRIPTOR_CACHE_BYTES,
            )),
            scopes: RefCell::new(HashMap::new()),
        }
    }

    pub fn read_file_header_by_id(
        &self,
        conn: &(impl SourceReadAccess + ?Sized),
        file_id: &FileEntryId,
        max_bytes: usize,
    ) -> Result<Vec<u8>, FileServiceError> {
        if let Some((source, resolver)) = &self.bound {
            return crate::file_service::bound_header::read_header(
                conn,
                &self.case_id,
                source,
                &self.descriptors,
                resolver,
                file_id,
                max_bytes,
            );
        }
        if self.case_id.is_empty() {
            return read_file_header_by_id(conn, file_id, max_bytes);
        }
        let scope = self.source_scope(conn)?;
        read_header_chunks(max_bytes, |offset, length| {
            scope.validate_cached()?;
            let get_cache = |key: &str| self.descriptors.borrow_mut().get(key).cloned();
            let set_cache = |key: &str, value: &Value| self.cache_descriptor(key, value);
            let mut bytes = read_file_bytes_for_case(
                (conn, self.case_id.as_str(), get_cache, set_cache),
                file_id,
                offset,
                length,
            )?;
            if let Err(error) = scope.validate_cached() {
                bytes.fill(0);
                return Err(error.into());
            }
            Ok(bytes)
        })
    }

    fn source_scope(
        &self,
        conn: &(impl SourceReadAccess + ?Sized),
    ) -> Result<source_kernel::source_runtime::read_scope::SourceReadScope, FileServiceError> {
        let source = persistence_source::control::identity::source_id(conn)?.ok_or_else(|| {
            FileServiceError::security("source-bound header read requires a source database")
        })?;
        if let Some(scope) = self.scopes.borrow().get(&source) {
            scope.validate_cached()?;
            return Ok(scope.clone());
        }
        let root = conn.case_root()?.ok_or_else(|| {
            FileServiceError::security("source-bound header read requires a case workspace")
        })?;
        let case = persistence_sqlite::CaseReadSession::open(&root.join("app.db"))?;
        let (reference, _) =
            persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(&case)
                .current(&self.case_id, &source)?;
        let scope =
            crate::source_runtime::content::acquire_catalog_scope(&case, &root, &reference)?;
        if self.scopes.borrow().len() >= 64 {
            return Err(FileServiceError::other(
                "source-bound header scope limit exceeded",
            ));
        }
        self.scopes.borrow_mut().insert(source, scope.clone());
        Ok(scope)
    }

    /// Stores one descriptor while keeping the map bounded per worker.
    pub(crate) fn cache_descriptor(&self, key: &str, value: &Value) {
        self.descriptors
            .borrow_mut()
            .insert(key.to_string(), value.clone());
    }
}

fn read_header_chunks(
    max_bytes: usize,
    mut read_chunk: impl FnMut(u64, u32) -> Result<Vec<u8>, FileServiceError>,
) -> Result<Vec<u8>, FileServiceError> {
    let mut bytes = Vec::with_capacity(max_bytes.min(infrastructure::constants::MAX_RANGE_LENGTH));
    let mut offset = 0u64;
    let mut remaining = max_bytes;
    while remaining > 0 {
        let chunk_len = remaining
            .min(infrastructure::constants::MAX_RANGE_LENGTH)
            .min(u32::MAX as usize) as u32;
        if chunk_len == 0 {
            break;
        }
        let chunk = match read_chunk(offset, chunk_len) {
            Ok(chunk) => chunk,
            Err(error) if error.is_read_offset_beyond_size() => break,
            Err(error) => return Err(error),
        };
        if chunk.is_empty() {
            break;
        }
        let is_short_read = chunk.len() < chunk_len as usize;
        offset = offset.saturating_add(chunk.len() as u64);
        remaining = remaining.saturating_sub(chunk.len());
        bytes.extend_from_slice(&chunk);
        if is_short_read {
            break;
        }
    }
    Ok(bytes)
}
