use std::{
    cell::Cell,
    fs, io,
    path::{Path, PathBuf},
};

use domain::{
    structure::{RevisionReadLease, SnapshotAnalysisReceipt, SourceRevisionRef},
    DataSourceId,
};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
};
use rusqlite::Connection;

use super::{AnalysisResultError, AnalysisResultScope, DIRECTORY_NAME};

pub(super) struct AnalysisSource {
    case: Connection,
    control: Connection,
    source: SourceRevisionRef,
    directory: PathBuf,
    dependencies: Vec<SourceRevisionRef>,
    leases: Vec<RevisionReadLease>,
    scope: AnalysisResultScope,
    current: bool,
    validated_versions: Cell<Option<(u64, u64)>>,
}

impl AnalysisSource {
    pub fn acquire(
        case_root: &Path,
        source: &SourceRevisionRef,
        scope: AnalysisResultScope,
        require_current: bool,
    ) -> Result<Self, AnalysisResultError> {
        let case_path = crate::control::path_safety::safe_existing_case_path(
            case_root,
            &case_root.join("app.db"),
        )?;
        let case = persistence_sqlite::open_existing_case_read_only(&case_path)?;
        let source_id = DataSourceId(source.source_id.clone());
        require_case(&case, source, require_current)?;
        let dependencies = if require_current {
            SourceRevisionRepo::new(&case).dependency_revisions(source)?
        } else {
            Vec::new()
        };
        let leases = dependencies
            .iter()
            .map(|reference| {
                if scope == AnalysisResultScope::PublishedGeneration {
                    RevisionReadLease::acquire_generation(&reference.case_id, &reference.source_id)
                } else {
                    RevisionReadLease::acquire(&reference.case_id, &reference.source_id)
                }
            })
            .collect();
        let database =
            crate::control::opening::registered_source_db_path(&case, case_root, &source_id)?;
        let database = crate::control::path_safety::safe_existing_case_path(case_root, &database)?;
        let directory = database
            .parent()
            .ok_or(AnalysisResultError::UnsafePath)?
            .to_path_buf();
        let control = crate::control::opening::open_registered_source_db_read_only(
            &case, case_root, &source_id,
        )?;
        let context = Self {
            case,
            control,
            source: source.clone(),
            directory,
            dependencies,
            leases,
            scope,
            current: require_current,
            validated_versions: Cell::new(None),
        };
        context.validate(require_current)?;
        Ok(context)
    }

    pub fn revision(&self) -> &SourceRevisionRef {
        &self.source
    }

    pub fn require_receipt_inputs(
        &self,
        receipt: &SnapshotAnalysisReceipt,
    ) -> Result<(), AnalysisResultError> {
        self.require_inputs(
            &receipt.source_revision,
            &receipt.dependency_revisions,
            &receipt.generation_identity,
        )
    }

    pub fn require_read_receipt(
        &self,
        receipt: &SnapshotAnalysisReceipt,
    ) -> Result<(), AnalysisResultError> {
        self.validate(false)?;
        if receipt.source_revision != self.source {
            return Err(AnalysisResultError::DependencyMismatch);
        }
        for reference in &receipt.dependency_revisions {
            if SourceRevisionRepo::new(&self.case)
                .find_revision(reference)?
                .is_none()
            {
                return Err(AnalysisResultError::DependencyMismatch);
            }
        }
        if self.scope == AnalysisResultScope::VerifiedPhysical {
            let id = DataSourceId(self.source.source_id.clone());
            let content = SourceRevisionRepo::new(&self.case)
                .find_revision(&self.source)?
                .ok_or(AnalysisResultError::SourceChanged)?;
            if !matches!(
                DataSourceRepo::new(&self.case).source_kind(&id)?,
                domain::DataSourceKind::Raw | domain::DataSourceKind::E01
            ) || content.metadata_identity.is_none()
                || receipt.dependency_revisions.as_slice()
                    != std::slice::from_ref(&receipt.source_revision)
            {
                return Err(AnalysisResultError::DependencyMismatch);
            }
            return Ok(());
        }
        self.require_generation_identity(&receipt.generation_identity)
    }

    pub(super) fn require_inputs(
        &self,
        source: &SourceRevisionRef,
        dependencies: &[SourceRevisionRef],
        generation_identity: &str,
    ) -> Result<(), AnalysisResultError> {
        self.validate(true)?;
        if *source != self.source || dependencies != self.dependencies {
            return Err(AnalysisResultError::DependencyMismatch);
        }
        if self.scope == AnalysisResultScope::VerifiedPhysical {
            let id = DataSourceId(self.source.source_id.clone());
            let (_, content) = SourceRevisionRepo::new(&self.case)
                .current(&self.source.case_id, &self.source.source_id)?;
            if !matches!(
                DataSourceRepo::new(&self.case).source_kind(&id)?,
                domain::DataSourceKind::Raw | domain::DataSourceKind::E01
            ) || content.metadata_identity.is_none()
                || self.dependencies.as_slice() != std::slice::from_ref(&self.source)
            {
                return Err(AnalysisResultError::DependencyMismatch);
            }
            return Ok(());
        }
        self.require_generation_identity(generation_identity)
    }

    fn require_generation_identity(&self, expected: &str) -> Result<(), AnalysisResultError> {
        if self.scope == AnalysisResultScope::PublishedGeneration && !self.current {
            self.find_generation(expected)?;
            return Ok(());
        }
        let current = crate::control::bound_source_generation_root(
            &self.control,
            &DataSourceId(self.source.source_id.clone()),
        )?;
        if generation_identity(&current, &self.source.source_id)? != expected {
            return Err(AnalysisResultError::GenerationMismatch);
        }
        Ok(())
    }

    fn find_generation(&self, expected: &str) -> Result<PathBuf, AnalysisResultError> {
        for entry in fs::read_dir(&self.directory)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if crate::control::generation::validate_generation_name(name).is_err() {
                continue;
            }
            let metadata = std::fs::symlink_metadata(entry.path())?;
            if !metadata.is_dir() || metadata.file_type().is_symlink() {
                continue;
            }
            let path = std::fs::canonicalize(entry.path())?;
            if path.parent() != Some(self.directory.as_path()) {
                continue;
            }
            let Ok(identity) = self.generation_identity(&path) else {
                continue;
            };
            if identity == expected {
                return Ok(path);
            }
        }
        Err(AnalysisResultError::GenerationMismatch)
    }

    fn generation_identity(&self, path: &Path) -> Result<String, AnalysisResultError> {
        generation_identity(path, &self.source.source_id)
    }

    pub(super) fn write_page_directory(&self) -> Result<PathBuf, AnalysisResultError> {
        self.validate(true)?;
        let path = self.analysis_parent(true)?.join("publication-pages");
        create_directory_if_absent(&path)?;
        require_local_directory(&path)?;
        Ok(path)
    }

    pub(super) fn read_page_directory(&self) -> Result<PathBuf, AnalysisResultError> {
        self.validate(false)?;
        let path = self.analysis_parent(false)?.join("publication-pages");
        require_local_directory(&path)?;
        Ok(path)
    }

    fn analysis_parent(&self, create: bool) -> Result<PathBuf, AnalysisResultError> {
        let parent = self.directory.join(DIRECTORY_NAME);
        if create {
            create_directory_if_absent(&parent)?;
        }
        require_local_directory(&parent)?;
        Ok(parent)
    }

    pub(super) fn validate(&self, require_current: bool) -> Result<(), AnalysisResultError> {
        if self.leases.iter().any(|lease| !lease.is_current()) {
            return Err(AnalysisResultError::SourceChanged);
        }
        let versions = (
            self.case
                .query_row("PRAGMA data_version", [], |row| row.get(0))
                .map_err(persistence_sqlite::DbError::from)?,
            self.control
                .query_row("PRAGMA data_version", [], |row| row.get(0))
                .map_err(persistence_sqlite::DbError::from)?,
        );
        if self.validated_versions.get() == Some(versions) {
            return Ok(());
        }
        require_case(&self.case, &self.source, require_current)?;
        if crate::detail::source_id(&self.control)?.as_deref()
            != Some(self.source.source_id.as_str())
            || DataSourceRepo::new(&self.control)
                .case_id(&DataSourceId(self.source.source_id.clone()))?
                .0
                != self.source.case_id
        {
            return Err(AnalysisResultError::SourceOwnerMismatch);
        }
        self.validated_versions.set(Some(versions));
        Ok(())
    }
}

fn require_case(
    case: &Connection,
    source: &SourceRevisionRef,
    require_current: bool,
) -> Result<(), AnalysisResultError> {
    if DataSourceRepo::new(case)
        .case_id(&DataSourceId(source.source_id.clone()))?
        .0
        != source.case_id
    {
        return Err(AnalysisResultError::SourceOwnerMismatch);
    }
    let revisions = SourceRevisionRepo::new(case);
    if require_current {
        revisions.require_current(source)?;
    } else if revisions.find_revision(source)?.is_none() {
        return Err(AnalysisResultError::SourceChanged);
    }
    Ok(())
}

fn generation_identity(path: &Path, source_id: &str) -> Result<String, AnalysisResultError> {
    let manifest = persistence_fjall::read_source_generation_manifest_at_path(path, source_id)?;
    Ok(serde_json::json!({"immutable": manifest.immutable_data_digest}).to_string())
}

fn create_directory_if_absent(path: &Path) -> Result<bool, AnalysisResultError> {
    match fs::create_dir(path) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn require_local_directory(path: &Path) -> Result<(), AnalysisResultError> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() || is_reparse_point(&metadata) {
        return Err(AnalysisResultError::UnsafePath);
    }
    let parent = path.parent().ok_or(AnalysisResultError::UnsafePath)?;
    let expected = parent
        .canonicalize()?
        .join(path.file_name().ok_or(AnalysisResultError::UnsafePath)?);
    if path.canonicalize()? != expected {
        return Err(AnalysisResultError::UnsafePath);
    }
    Ok(())
}

fn is_reparse_point(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        let _ = metadata;
        false
    }
}
