use std::path::Path;

use domain::{
    evidence_task::{EvidenceTaskRequest, RegistrySessionInput, TaskInputIdentity},
    structure::SourceBinding,
    CaseId, DataSourceId,
};
use source_kernel::source_runtime::read_scope::{
    binding_for_scope, require_match, SourceReadScope,
};
use transport::CommandError;

pub struct PreparedTaskInput {
    pub scope: SourceReadScope,
    pub identity: TaskInputIdentity,
}

pub struct PreparedRegistryInput {
    pub session: RegistrySessionInput,
    pub scope: SourceReadScope,
}

impl PreparedTaskInput {
    pub fn binding(&self) -> &SourceBinding {
        self.identity.binding()
    }

    pub fn validate(
        &self,
        connection: &rusqlite::Connection,
        root: &Path,
        case: &CaseId,
        request: &EvidenceTaskRequest,
    ) -> Result<(), CommandError> {
        if request.source() != Some(self.scope.source()) {
            return Err(changed());
        }
        require_match(&self.scope, Some(self.binding()))
            .map_err(CommandError::from_typed_service_error)?;
        if let TaskInputIdentity::Source {
            input_fingerprint, ..
        } = &self.identity
        {
            if &fingerprint(connection, root, case, request)? != input_fingerprint {
                return Err(changed());
            }
        }
        Ok(())
    }
}

pub(super) fn prepare(
    connection: &rusqlite::Connection,
    root: &Path,
    case: &CaseId,
    request: &EvidenceTaskRequest,
    registry: Option<PreparedRegistryInput>,
) -> Result<PreparedTaskInput, CommandError> {
    request
        .validate(&case.0)
        .map_err(|error| CommandError::invalid_input(error.to_string()))?;
    let revision = request.source().expect("validated task source");
    persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(connection)
        .require_current(revision)
        .map_err(CommandError::from_typed_service_error)?;
    let file = match request {
        EvidenceTaskRequest::Digest(request) => match &request.target {
            domain::evidence_task::DigestTarget::File(file) => Some(file),
            _ => None,
        },
        EvidenceTaskRequest::NestedImport(request) => Some(&request.file_ref),
        EvidenceTaskRequest::RegistrySearch(request) => Some(&request.file_ref),
        _ => None,
    };
    let mut scope = if let Some(registry) = &registry {
        registry.scope.clone()
    } else if let Some(file) = file {
        evidence_access::file_service::resolve_catalog_file_reference(connection, root, case, file)
            .map_err(CommandError::from_typed_service_error)?
            .1
    } else if matches!(request, EvidenceTaskRequest::ContentIndex(_)) {
        evidence_access::source_runtime::content::acquire_catalog_scope(connection, root, revision)
            .map_err(CommandError::from_service_error)?
    } else {
        evidence_access::structure_access::acquire_registered_scope(connection, root, revision)
            .map_err(CommandError::from_service_error)?
    };
    if let Some(file) = file.filter(|_| registry.is_none()) {
        scope = bind_file(connection, root, case, file, scope)?;
    }
    let binding = binding_for_scope(&scope);
    let identity = match request {
        EvidenceTaskRequest::RegistrySearch(request) => {
            let prepared = registry.ok_or_else(|| {
                CommandError::invalid_input("registry task requires an opened session")
            })?;
            let session = prepared.session;
            if session.file_ref != request.file_ref || session.session_id != request.session_id {
                return Err(changed());
            }
            source_kernel::source_runtime::read_scope::require_generation(
                &scope,
                request
                    .file_ref
                    .generation()
                    .expect("validated file generation"),
            )
            .map_err(CommandError::from_typed_service_error)?;
            TaskInputIdentity::RegistrySession { binding, session }
        }
        _ => TaskInputIdentity::Source {
            binding,
            input_fingerprint: fingerprint(connection, root, case, request)?,
        },
    };
    scope
        .validate_full()
        .map_err(CommandError::from_service_error)?;
    Ok(PreparedTaskInput { scope, identity })
}

fn bind_file(
    connection: &rusqlite::Connection,
    root: &Path,
    case: &CaseId,
    reference: &domain::evidence_lineage::EvidenceRef,
    scope: SourceReadScope,
) -> Result<SourceReadScope, CommandError> {
    let id = DataSourceId(scope.source().source_id.clone());
    let repository =
        persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(connection);
    let path = match repository
        .source_kind(&id)
        .map_err(CommandError::from_service_error)?
    {
        domain::DataSourceKind::LogicalDirectory => {
            let global = source_kernel::source_db::GlobalFileId::new(
                id.clone(),
                domain::FileEntryId(
                    reference
                        .local_id()
                        .expect("validated file reference")
                        .into(),
                ),
            )
            .encode()
            .0;
            let (_, source) = evidence_access::file_service::open_source_for_file_id(
                connection, root, case, &global,
            )
            .map_err(CommandError::from_typed_service_error)?;
            let context = evidence_access::file_service::SourceReadContext::new_bound(
                &source,
                connection,
                root,
                scope.clone(),
            )
            .map_err(CommandError::from_typed_service_error)?;
            Some(
                evidence_access::file_service::get_file_path_for_entry(
                    context,
                    reference.local_id().expect("validated file reference"),
                )
                .map_err(CommandError::from_typed_service_error)?,
            )
        }
        domain::DataSourceKind::LogicalArchive => Some(std::path::PathBuf::from(
            repository
                .source_path(&id)
                .map_err(CommandError::from_service_error)?,
        )),
        _ => None,
    };
    match path {
        Some(path) => scope
            .with_backing_files(&[path])
            .map_err(CommandError::from_service_error),
        None => Ok(scope),
    }
}

pub fn fingerprint(
    connection: &rusqlite::Connection,
    root: &Path,
    case: &CaseId,
    request: &EvidenceTaskRequest,
) -> Result<String, CommandError> {
    let source = request
        .source()
        .ok_or_else(|| CommandError::invalid_input("task source is required"))?;
    let source_id = &source.source_id;
    let file = match request {
        EvidenceTaskRequest::Digest(request) => match &request.target {
            domain::evidence_task::DigestTarget::File(file) => Some(file),
            _ => None,
        },
        EvidenceTaskRequest::NestedImport(request) => Some(&request.file_ref),
        EvidenceTaskRequest::RegistrySearch(_) => {
            return Err(CommandError::invalid_input(
                "registry input uses a session fingerprint",
            ))
        }
        _ => None,
    };
    let global = file.map(|reference| {
        source_kernel::source_db::GlobalFileId::new(
            DataSourceId(source_id.clone()),
            domain::FileEntryId(
                reference
                    .local_id()
                    .expect("validated file reference")
                    .into(),
            ),
        )
        .encode()
        .0
    });
    let identity = evidence_access::digest_service::identity::snapshot(
        connection,
        root,
        case,
        &evidence_access::digest_service::DigestTarget {
            data_source_id: Some(source_id),
            file_id: global.as_deref(),
            partition_index: None,
        },
    )
    .map_err(CommandError::from_typed_service_error)?;
    if identity.capture.source != *source {
        return Err(changed());
    }
    Ok(match request {
        EvidenceTaskRequest::CarvePng(_) => format!(
            "{}:{}",
            evidence_core::carving::PNG_VALIDATOR_VERSION,
            identity.revision
        ),
        EvidenceTaskRequest::CarveZip(_) => format!(
            "{}:{}",
            evidence_core::carving::ZIP_VALIDATOR_VERSION,
            identity.revision
        ),
        _ => identity.revision,
    })
}

pub(super) fn changed() -> CommandError {
    let mut error = CommandError::conflict("Evidence task input changed");
    error.code = "EVIDENCE_BINDING_CHANGED".into();
    error
}
