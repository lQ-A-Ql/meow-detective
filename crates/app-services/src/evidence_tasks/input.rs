use std::path::Path;

use super::EvidenceTaskError;
use domain::{
    evidence_task::{EvidenceTaskRequest, RegistrySessionInput, TaskInputIdentity},
    structure::SourceBinding,
    CaseId, DataSourceId,
};
use source_kernel::source_runtime::read_scope::{
    binding_for_scope, require_match, SourceReadScope,
};

pub struct PreparedTaskInput {
    scope: SourceReadScope,
    identity: TaskInputIdentity,
    request: EvidenceTaskRequest,
    case_root: std::path::PathBuf,
}

pub struct PreparedRegistryInput {
    session: RegistrySessionInput,
    scope: SourceReadScope,
}

impl PreparedRegistryInput {
    pub fn new(
        session: RegistrySessionInput,
        scope: SourceReadScope,
    ) -> Result<Self, EvidenceTaskError> {
        let generation = session.file_ref.generation().ok_or_else(|| {
            EvidenceTaskError::InvalidInput("registry file generation is required".into())
        })?;
        source_kernel::source_runtime::read_scope::require_generation(&scope, generation)?;
        if session.session_id.trim().is_empty() || session.source_fingerprint.trim().is_empty() {
            return Err(EvidenceTaskError::InvalidInput(
                "registry session identity is required".into(),
            ));
        }
        Ok(Self { session, scope })
    }
}

impl PreparedTaskInput {
    pub fn scope(&self) -> &SourceReadScope {
        &self.scope
    }

    pub fn identity(&self) -> &TaskInputIdentity {
        &self.identity
    }

    pub(super) fn request(&self) -> &EvidenceTaskRequest {
        &self.request
    }

    pub fn binding(&self) -> &SourceBinding {
        self.identity.binding()
    }

    pub(crate) fn validate_content_index(
        &self,
        connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        root: &Path,
        case: &CaseId,
    ) -> Result<(), crate::content_index_service::ContentIndexError> {
        let request =
            EvidenceTaskRequest::ContentIndex(domain::evidence_task::ContentIndexRequest {
                source_revision: self.scope.source().clone(),
            });
        if self.request != request
            || self.scope.source().case_id != case.0
            || root.canonicalize()? != self.case_root
        {
            return Err(crate::content_index_service::ContentIndexError::InputChanged);
        }
        let TaskInputIdentity::Source {
            input_fingerprint, ..
        } = &self.identity
        else {
            return Err(crate::content_index_service::ContentIndexError::InputChanged);
        };
        let path = connection
            .database_path()
            .ok_or(crate::content_index_service::ContentIndexError::InputChanged)?;
        if path.canonicalize()? != self.case_root.join("app.db").canonicalize()? {
            return Err(crate::content_index_service::ContentIndexError::InputChanged);
        }
        self.scope.validate_full()?;
        if source_fingerprint(connection, root, case, &request)? != *input_fingerprint {
            return Err(crate::content_index_service::ContentIndexError::InputChanged);
        }
        Ok(())
    }

    pub fn validate(
        &self,
        connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        root: &Path,
        case: &CaseId,
        request: &EvidenceTaskRequest,
    ) -> Result<(), EvidenceTaskError> {
        if request != &self.request
            || request.source() != Some(self.scope.source())
            || case.0 != self.scope.source().case_id
            || root.canonicalize()? != self.case_root
        {
            return Err(changed());
        }
        let database = connection
            .database_path()
            .ok_or(EvidenceTaskError::InvalidState(
                "evidence task requires a case database",
            ))?;
        if database.canonicalize()? != self.case_root.join("app.db").canonicalize()? {
            return Err(changed());
        }
        require_match(&self.scope, Some(self.binding()))?;
        if let TaskInputIdentity::Source {
            input_fingerprint, ..
        } = &self.identity
        {
            if fingerprint(connection, root, case, request)? != *input_fingerprint {
                return Err(changed());
            }
        }
        Ok(())
    }
}

pub(super) fn prepare(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    case: &CaseId,
    request: &EvidenceTaskRequest,
    registry: Option<PreparedRegistryInput>,
) -> Result<PreparedTaskInput, EvidenceTaskError> {
    request.validate(&case.0)?;
    let revision = request.source().expect("validated task source");
    persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(connection)
        .require_current(revision)?;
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
        evidence_access::file_service::resolve_catalog_file_reference(connection, root, case, file)?
            .1
    } else if matches!(request, EvidenceTaskRequest::ContentIndex(_)) {
        evidence_access::source_runtime::content::acquire_catalog_scope(connection, root, revision)?
    } else {
        evidence_access::structure_access::acquire_registered_scope(connection, root, revision)?
    };
    if let Some(file) = file.filter(|_| registry.is_none()) {
        scope = bind_file(connection, root, case, file, scope)?;
    }
    let binding = binding_for_scope(&scope);
    let identity = match request {
        EvidenceTaskRequest::RegistrySearch(request) => {
            let prepared = registry.ok_or_else(|| {
                EvidenceTaskError::InvalidInput("registry task requires an opened session".into())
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
            )?;
            TaskInputIdentity::RegistrySession { binding, session }
        }
        _ => TaskInputIdentity::Source {
            binding,
            input_fingerprint: fingerprint(connection, root, case, request)?,
        },
    };
    scope.validate_full()?;
    Ok(PreparedTaskInput {
        scope,
        identity,
        request: request.clone(),
        case_root: root.canonicalize()?,
    })
}

fn bind_file(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    case: &CaseId,
    reference: &domain::evidence_lineage::EvidenceRef,
    scope: SourceReadScope,
) -> Result<SourceReadScope, EvidenceTaskError> {
    let id = DataSourceId(scope.source().source_id.clone());
    let repository =
        persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(connection);
    let path = match repository.source_kind(&id)? {
        domain::DataSourceKind::LogicalDirectory => {
            let global = persistence_source::control::GlobalFileId::new(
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
            )?;
            let context = evidence_access::file_service::SourceReadContext::new_bound(
                &source,
                connection,
                root,
                scope.clone(),
            )?;
            Some(evidence_access::file_service::get_file_path_for_entry(
                context,
                reference.local_id().expect("validated file reference"),
            )?)
        }
        domain::DataSourceKind::LogicalArchive => {
            Some(std::path::PathBuf::from(repository.source_path(&id)?))
        }
        _ => None,
    };
    match path {
        Some(path) => Ok(scope.with_backing_files(&[path])?),
        None => Ok(scope),
    }
}

pub fn fingerprint(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    case: &CaseId,
    request: &EvidenceTaskRequest,
) -> Result<String, EvidenceTaskError> {
    source_fingerprint(connection, root, case, request).map_err(EvidenceTaskError::from)
}

pub(crate) fn source_fingerprint(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    case: &CaseId,
    request: &EvidenceTaskRequest,
) -> Result<String, evidence_access::digest_service::DigestServiceError> {
    use evidence_access::digest_service::DigestServiceError;
    let source = request.source().ok_or(DigestServiceError::InvalidInput)?;
    let source_id = &source.source_id;
    let file = match request {
        EvidenceTaskRequest::Digest(request) => match &request.target {
            domain::evidence_task::DigestTarget::File(file) => Some(file),
            _ => None,
        },
        EvidenceTaskRequest::NestedImport(request) => Some(&request.file_ref),
        EvidenceTaskRequest::RegistrySearch(_) => return Err(DigestServiceError::InvalidInput),
        _ => None,
    };
    let global = file.map(|reference| {
        persistence_source::control::GlobalFileId::new(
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
    )?;
    if identity.capture.source != *source {
        return Err(DigestServiceError::EvidenceChanged);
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

pub(super) fn changed() -> EvidenceTaskError {
    EvidenceTaskError::InputChanged
}
