use std::ops::Deref;
use std::path::Path;

use domain::{
    evidence_lineage::{EvidenceRef, GenerationRef},
    CaseId, DataSourceId, FileEntry,
};
use evidence_access::file_service::read_file_bytes_for_case;
use persistence_source::SourceReadSession;
use persistence_sqlite::{CaseReadAccess, DbError, DbResult};
use source_kernel::source_runtime::SourceReadScope;

pub(super) struct NetworkInput {
    pub connection: SourceReadSession,
    pub generation: GenerationRef,
    is_logical_directory: bool,
    scope: SourceReadScope,
    reader: evidence_access::file_service::SourceReadSession,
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
        connection: &(impl CaseReadAccess + ?Sized),
        root: &Path,
        case: &CaseId,
        source: &DataSourceId,
    ) -> DbResult<Self> {
        let (reference, _) = persistence_sqlite::repositories::SourceRevisionRepo::new(connection)
            .current(&case.0, &source.0)?;
        let scope =
            evidence_access::source_runtime::acquire_catalog_scope(connection, root, &reference)?;
        let generation = scope.generation_ref().map_err(error)?;
        let reader =
            evidence_access::file_service::SourceReadSession::open_bound(root, scope.clone())
                .map_err(error)?;
        let is_logical_directory =
            persistence_sqlite::repositories::DataSourceRepo::new(connection)
                .source_kind(source)?
                == domain::DataSourceKind::LogicalDirectory;
        let connection = SourceReadSession::open_registered(connection, root, source)?;
        Ok(Self {
            connection,
            generation,
            is_logical_directory,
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
        let mut cni_count = 0usize;
        let mut kubernetes_count = 0usize;
        let mut accept = |entry: &FileEntry| {
            if !entry.is_file() {
                return false;
            }
            if is_cni_candidate(&entry.path) && cni_count < 128 {
                cni_count += 1;
                true
            } else if super::kubernetes_network_facts::is_resource_candidate(&entry.path)
                && kubernetes_count < 256
            {
                kubernetes_count += 1;
                true
            } else {
                false
            }
        };
        let source_id = &self.generation.source_revision().source_id;
        let repo = persistence_source::repositories::FileRepo::new(&self.connection);
        if self.is_logical_directory {
            let mut entries = Vec::new();
            repo.visit_all(Some(source_id), |entry| {
                if accept(&entry) {
                    entries.push(entry);
                }
                Ok(())
            })?;
            return Ok(entries);
        }
        repo.find_fact_candidates_or_visit_all(
            source_id,
            &[],
            &[],
            &[
                "etc/cni/net.d/",
                "etc/kubernetes/",
                "var/lib/kubelet/",
                "var/lib/rancher/",
                "etc/rancher/",
            ],
            384,
            accept,
        )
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
