use std::ops::Deref;
use std::path::Path;

use domain::{
    evidence_lineage::{EvidenceRef, GenerationRef},
    CaseId, DataSourceId, FileEntry,
};
use evidence_access::file_service::{read_file_bytes_for_case, SourceReadSession};
use persistence_sqlite::{DbError, DbResult};
use source_kernel::source_runtime::read_scope::SourceReadScope;

pub(super) struct NetworkInput {
    pub connection: rusqlite::Connection,
    pub generation: GenerationRef,
    scope: SourceReadScope,
    reader: SourceReadSession,
}

pub(super) struct NetworkFile<'a> {
    entry: &'a FileEntry,
    pub evidence_ref: EvidenceRef,
}

impl Deref for NetworkFile<'_> {
    type Target = FileEntry;

    fn deref(&self) -> &FileEntry {
        self.entry
    }
}

impl NetworkInput {
    pub fn open(
        connection: &rusqlite::Connection,
        root: &Path,
        case: &CaseId,
        source: &DataSourceId,
    ) -> DbResult<Self> {
        let (reference, _) =
            persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
                connection,
            )
            .current(&case.0, &source.0)?;
        let scope = evidence_access::source_runtime::content::acquire_catalog_scope(
            connection, root, &reference,
        )?;
        let generation = scope.generation_ref().map_err(error)?;
        let reader = SourceReadSession::open(root, case, source)
            .and_then(|reader| reader.configured(|context| context.with_read_scope(scope.clone())))
            .map_err(error)?;
        let connection = source_kernel::source_db::open_registered_source_db_read_only(
            connection, root, source,
        )?;
        Ok(Self {
            connection,
            generation,
            scope,
            reader,
        })
    }

    pub fn file<'a>(&self, entry: &'a FileEntry) -> DbResult<NetworkFile<'a>> {
        if entry.data_source_id.0 != self.generation.source_revision().source_id {
            return Err(DbError::System(
                "network file belongs to another source".into(),
            ));
        }
        Ok(NetworkFile {
            entry,
            evidence_ref: EvidenceRef::file(self.generation.clone(), entry.id.clone())
                .map_err(error)?,
        })
    }

    pub fn candidate_files(&self) -> DbResult<Vec<FileEntry>> {
        let mut entries = Vec::new();
        let mut cni_count = 0;
        let mut kubernetes_count = 0;
        persistence_source::repositories::file_repo::FileRepo::new(&self.connection).visit_all(
            Some(&self.generation.source_revision().source_id),
            |entry| {
                if !entry.is_file() {
                    return Ok(());
                }
                if is_cni_candidate(&entry.path) && cni_count < 128 {
                    cni_count += 1;
                    entries.push(entry);
                } else if super::kubernetes_network_facts::is_resource_candidate(&entry.path)
                    && kubernetes_count < 256
                {
                    kubernetes_count += 1;
                    entries.push(entry);
                }
                Ok(())
            },
        )?;
        Ok(entries)
    }

    pub fn read(&mut self, file: &NetworkFile<'_>, limit: u32) -> DbResult<Vec<u8>> {
        self.reader
            .with_context(|context| {
                read_file_bytes_for_case(
                    context,
                    &file.id,
                    0,
                    file.size.unwrap_or(0).min(u64::from(limit)) as u32,
                )
            })
            .map_err(error)
    }

    pub fn validate(&self) -> DbResult<()> {
        self.scope.validate_full().map_err(error)
    }

    pub fn scope(&self) -> SourceReadScope {
        self.scope.clone()
    }
}

fn error(error: impl std::fmt::Display) -> DbError {
    DbError::System(error.to_string())
}

pub(super) fn is_cni_candidate(path: &str) -> bool {
    let path = path.replace('\\', "/").to_ascii_lowercase();
    path.contains("/etc/cni/net.d/")
        && (path.ends_with(".json") || path.ends_with(".conf") || path.ends_with(".conflist"))
}
