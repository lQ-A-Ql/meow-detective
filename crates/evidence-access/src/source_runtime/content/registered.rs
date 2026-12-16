use std::{ops::Deref, path::Path};

use domain::structure::{PhysicalContentBinding, SourceRevisionRef};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
};
use sha2::{Digest, Sha256};

use super::SourceContent;

pub(crate) struct PreparedContent {
    pub content: SourceContent,
    pub binding: PhysicalContentBinding,
    pub permit: source_kernel::resource_budget::ResourcePermit,
    pub _store: persistence_source::store::SourceReadHandle,
}

impl Deref for PreparedContent {
    type Target = SourceContent;

    fn deref(&self) -> &Self::Target {
        &self.content
    }
}

pub fn persist_registered_content(
    conn: &(impl persistence_source::SourceWriteAccess + ?Sized),
    source: &SourceRevisionRef,
    content: &SourceContent,
) -> persistence_sqlite::DbResult<()> {
    content.validate().map_err(error)?;
    content.snapshot.validate().map_err(error)?;
    let payload = serde_json::to_vec(content).map_err(error)?;
    let manifest_sha256 = physical_manifest_sha256(content).map_err(error)?;
    persistence_source::repositories::physical_content_repo::write_physical_content(
        conn,
        &PhysicalContentBinding {
            source: source.clone(),
            logical_size: content.logical_size,
            metadata_identity: content.metadata_identity(),
            manifest_sha256,
            backing_paths: content.snapshot.paths().map(Path::to_path_buf).collect(),
        },
        &payload,
    )
}

pub(crate) fn physical_manifest_sha256(content: &SourceContent) -> std::io::Result<String> {
    let payload = serde_json::to_vec(content).map_err(std::io::Error::other)?;
    Ok(hex::encode(Sha256::digest(&payload)))
}

pub fn load_registered_content(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    source: &SourceRevisionRef,
) -> persistence_sqlite::DbResult<(
    SourceContent,
    source_kernel::resource_budget::ResourcePermit,
)> {
    let prepared = prepare_registered_content(conn, root, source)?;
    Ok((prepared.content, prepared.permit))
}

pub(crate) fn prepare_registered_content(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    source: &SourceRevisionRef,
) -> persistence_sqlite::DbResult<PreparedContent> {
    SourceRevisionRepo::new(conn).require_current(source)?;
    let (_, revision) =
        SourceRevisionRepo::new(conn).current(&source.case_id, &source.source_id)?;
    let bytes = SourceContent::estimated_bytes();
    let permit = source_kernel::resource_budget::global_pool()
        .acquire(
            source_kernel::resource_budget::Resources {
                bytes,
                metadata: bytes,
                ..Default::default()
            },
            None,
        )
        .map_err(error)?;
    let control = persistence_source::control::open_registered_source_db_read_only(
        conn,
        root,
        &domain::DataSourceId(source.source_id.clone()),
    )?;
    let physical = persistence_source::repositories::physical_content_repo::read_physical_content(
        &control, source,
    )?;
    let binding = physical.binding;
    let content: SourceContent = serde_json::from_slice(&physical.manifest).map_err(error)?;
    content.validate().map_err(error)?;
    let sources = DataSourceRepo::new(conn);
    let id = domain::DataSourceId(source.source_id.clone());
    if content.logical_size != revision.logical_size
        || revision.metadata_identity.as_deref() != Some(content.metadata_identity().as_str())
        || binding.logical_size != content.logical_size
        || binding.metadata_identity != content.metadata_identity()
        || binding.manifest_sha256 != physical_manifest_sha256(&content).map_err(error)?
        || sources.source_kind(&id)? != content.source_kind
        || Path::new(&sources.source_path(&id)?)
            .canonicalize()
            .map_err(error)?
            != Path::new(&content.source_path)
                .canonicalize()
                .map_err(error)?
    {
        return Err(error(
            "registered physical content differs from source revision",
        ));
    }
    Ok(PreparedContent {
        content,
        binding,
        permit,
        _store: physical.store,
    })
}

pub(crate) fn physical_backing_paths(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    source: &SourceRevisionRef,
) -> persistence_sqlite::DbResult<Vec<std::path::PathBuf>> {
    let mut paths = std::collections::BTreeSet::new();
    for dependency in SourceRevisionRepo::new(conn).dependency_revisions(source)? {
        let id = domain::DataSourceId(dependency.source_id.clone());
        if !matches!(
            DataSourceRepo::new(conn).source_kind(&id)?,
            domain::DataSourceKind::Raw | domain::DataSourceKind::E01
        ) {
            continue;
        }
        let control =
            persistence_source::control::open_registered_source_db_read_only(conn, root, &id)?;
        let binding =
            persistence_source::repositories::physical_content_repo::read_physical_content_binding(
                &control,
                &dependency,
            )?;
        let (_, revision) =
            SourceRevisionRepo::new(conn).current(&dependency.case_id, &dependency.source_id)?;
        if binding.logical_size != revision.logical_size
            || revision.metadata_identity.as_deref() != Some(binding.metadata_identity.as_str())
        {
            return Err(error(
                "physical backing identity differs from source revision",
            ));
        }
        paths.extend(binding.backing_paths);
    }
    Ok(paths.into_iter().collect())
}

pub fn acquire_catalog_scope(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    source: &SourceRevisionRef,
) -> persistence_sqlite::DbResult<source_kernel::source_runtime::read_scope::SourceReadScope> {
    let mut scope =
        source_kernel::source_runtime::read_scope::SourceReadScope::acquire(root, source)
            .map_err(error)?;
    let sources = DataSourceRepo::new(conn);
    let mut contents = Vec::new();
    let mut paths = std::collections::BTreeSet::new();
    for dependency in scope.dependencies() {
        let id = domain::DataSourceId(dependency.source_id.clone());
        if matches!(
            sources.source_kind(&id)?,
            domain::DataSourceKind::Raw | domain::DataSourceKind::E01
        ) {
            let content = load_registered_content(conn, root, dependency)?;
            paths.extend(content.0.snapshot.paths().map(Path::to_path_buf));
            contents.push(content);
        }
    }
    if !paths.is_empty() {
        scope = scope
            .with_backing_files(&paths.into_iter().collect::<Vec<_>>())
            .map_err(error)?;
        for (content, _permit) in &contents {
            content.snapshot.validate().map_err(error)?;
        }
    }
    scope.validate_full().map_err(error)?;
    Ok(scope)
}

fn error(error: impl std::fmt::Display) -> persistence_sqlite::DbError {
    persistence_sqlite::DbError::System(error.to_string())
}
