use std::sync::Arc;

use domain::{
    structure::{AcquisitionId, SourceCaptureRef, SourceRevisionContent},
    DataSource, DataSourceKind,
};
use evidence_access::source_runtime::{SourceIdentity, SourceRuntime};
use evidence_core::SharedReaderFactory;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;

use crate::import_pipeline::{context::ImportJobContext, runtime, source_revision};

use super::{observation::CatalogObservation, CatalogInputPolicy, NativeCatalogError};

pub(super) struct PreparedInput {
    pub acquisition: AcquisitionId,
    pub expected: Option<SourceCaptureRef>,
    pub(super) factory: Option<SharedReaderFactory>,
    observation: CatalogObservation,
}

pub(super) fn prepare(
    ctx: &ImportJobContext<'_>,
    source: &DataSource,
    policy: &CatalogInputPolicy,
) -> Result<PreparedInput, NativeCatalogError> {
    validate_registration(ctx, source)?;
    let observation = CatalogObservation::prepare(ctx, source)?;
    match policy {
        CatalogInputPolicy::Frozen(capture) => frozen(ctx, source, capture, observation),
        CatalogInputPolicy::Observe(acquisition) => observed(ctx, source, acquisition, observation),
    }
}

impl PreparedInput {
    pub(super) fn bind(
        &mut self,
        ctx: &mut ImportJobContext<'_>,
        source: &DataSource,
        initialize: bool,
    ) -> Result<(), NativeCatalogError> {
        let Some(factory) = self.factory.take() else {
            return Ok(());
        };
        runtime::bind_resume_view(ctx, source, factory.as_ref(), initialize)?;
        let capture = self
            .expected
            .as_ref()
            .expect("block catalog input has a registered revision");
        if ctx.initial_catalog
            && ctx.import_config.collection_plan.is_none()
            && ctx.source_connection()?.generation_name()? != "source.fjall"
        {
            let content = evidence_access::source_runtime::capture_source_content_factory(
                &source.source_path,
                &source.kind,
                &factory,
                ctx.options.cancel_token,
            )?;
            let (_, revision) =
                SourceRevisionRepo::new(&*ctx.conn).current(&ctx.case_id.0, &source.id.0)?;
            if revision.metadata_identity.as_deref() != Some(content.metadata_identity().as_str()) {
                return Err(NativeCatalogError::SourceChanged);
            }
            evidence_access::source_runtime::persist_registered_content(
                ctx.source_connection()?,
                &capture.source,
                &content,
            )?;
        }
        source_revision::persist_collection_content(
            ctx,
            source,
            factory.as_ref(),
            &capture.source,
        )?;
        let runtime = Arc::new(SourceRuntime::new(
            SourceIdentity {
                case_id: capture.source.case_id.clone(),
                data_source_id: source.id.clone(),
                revision: capture.source.revision,
                source_kind: source.kind.clone(),
                path: source.source_path.clone(),
            },
            factory,
        ));
        runtime
            .publication_lease()
            .bind_pool(ctx.resource_pool.clone());
        ctx.runtime = Some(runtime);
        Ok(())
    }

    pub(super) fn validate(&self, ctx: &ImportJobContext<'_>) -> Result<(), NativeCatalogError> {
        source_revision::validate_collection_inputs(ctx)?;
        self.observation.validate()?;
        if let Some(capture) = &self.expected {
            SourceRevisionRepo::new(&*ctx.conn).require_current(&capture.source)?;
        }
        runtime::validate_current(&*ctx.conn, ctx.runtime.as_deref())?;
        Ok(())
    }

    pub(super) fn validate_observation(&self) -> Result<(), NativeCatalogError> {
        self.observation.validate()
    }
}

fn validate_registration(
    ctx: &ImportJobContext<'_>,
    source: &DataSource,
) -> Result<(), NativeCatalogError> {
    if !cfg!(feature = "android")
        && ctx.import_config.platform == domain::DataSourcePlatform::Android
    {
        return Err(NativeCatalogError::UnsupportedSourceKind);
    }
    validate_registered_source(&*ctx.conn, ctx.case_id, source)?;
    if ctx.import_config.kind != source.kind
        || !same_input_path(
            &source.kind,
            &ctx.import_config.source_path,
            &source.source_path,
        )?
        || ctx
            .import_config
            .existing_data_source_id
            .as_ref()
            .is_some_and(|id| *id != source.id)
    {
        return Err(NativeCatalogError::SourceIdentity);
    }
    if DataSourceRepo::new(&*ctx.conn)
        .find_storage(&source.id)?
        .is_some_and(|storage| matches!(storage.import_state.as_str(), "ready" | "ready_metadata"))
    {
        return Err(NativeCatalogError::PublishedCatalogImmutable);
    }
    match source.kind {
        DataSourceKind::CephRbd
        | DataSourceKind::CephFs
        | DataSourceKind::MdRaid
        | DataSourceKind::LvmLogicalVolume
        | DataSourceKind::BtrfsPool => Err(NativeCatalogError::DerivedSource),
        DataSourceKind::LocalDisk
            if ctx.import_config.platform != domain::DataSourcePlatform::Windows =>
        {
            Err(NativeCatalogError::SourceIdentity)
        }
        DataSourceKind::AndroidSparse
            if ctx.import_config.platform != domain::DataSourcePlatform::Android =>
        {
            Err(NativeCatalogError::SourceIdentity)
        }
        _ => Ok(()),
    }
}

fn same_input_path(
    kind: &DataSourceKind,
    configured: &std::path::Path,
    registered: &std::path::Path,
) -> Result<bool, std::io::Error> {
    if matches!(
        kind,
        DataSourceKind::LocalDisk | DataSourceKind::NestedRange
    ) {
        return Ok(configured == registered);
    }
    Ok(configured.canonicalize()? == registered.canonicalize()?)
}

pub(super) fn validate_registered_source(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_id: &domain::CaseId,
    source: &DataSource,
) -> Result<(), NativeCatalogError> {
    let repo = DataSourceRepo::new(connection);
    if repo.case_id(&source.id)? != *case_id
        || repo.source_kind(&source.id)? != source.kind
        || std::path::Path::new(&repo.source_path(&source.id)?) != source.source_path
    {
        return Err(NativeCatalogError::SourceIdentity);
    }
    Ok(())
}

fn frozen(
    ctx: &ImportJobContext<'_>,
    source: &DataSource,
    capture: &SourceCaptureRef,
    observation: CatalogObservation,
) -> Result<PreparedInput, NativeCatalogError> {
    capture
        .validate()
        .map_err(|_| NativeCatalogError::SourceIdentity)?;
    if capture.source.case_id != ctx.case_id.0 || capture.source.source_id != source.id.0 {
        return Err(NativeCatalogError::SourceIdentity);
    }
    if !matches!(
        source.kind,
        DataSourceKind::Raw | DataSourceKind::E01 | DataSourceKind::NestedRange
    ) {
        return Err(NativeCatalogError::ObservationRequired);
    }
    let repo = SourceRevisionRepo::new(&*ctx.conn);
    repo.require_current(&capture.source)?;
    let (_, content) = repo.current(&ctx.case_id.0, &source.id.0)?;
    if content.acquisition_id != capture.acquisition_id {
        return Err(NativeCatalogError::AcquisitionIdentity);
    }
    let factory = runtime::open_factory(ctx, source)?;
    if content.logical_size != factory.logical_size() {
        return Err(persistence_sqlite::DbError::SourceRevisionChanged.into());
    }
    let metadata_identity = if matches!(source.kind, DataSourceKind::Raw | DataSourceKind::E01) {
        Some(
            evidence_access::source_runtime::SourceSnapshot::capture_images(&[
                evidence_access::datasource_service::LvmDiscoverySource::new(
                    &source.source_path,
                    source.kind.clone(),
                ),
            ])?
            .metadata_identity(),
        )
    } else {
        factory.metadata_identity().map(str::to_owned)
    };
    if content
        .metadata_identity
        .as_ref()
        .is_some_and(|expected| metadata_identity.as_ref() != Some(expected))
    {
        return Err(persistence_sqlite::DbError::SourceRevisionChanged.into());
    }
    let factory = if matches!(source.kind, DataSourceKind::Raw | DataSourceKind::E01) {
        let (content, _permit) = evidence_access::source_runtime::load_registered_content(
            &*ctx.conn,
            ctx.case_root,
            &capture.source,
        )?;
        evidence_access::source_runtime::SnapshotFactory::wrap(factory, Arc::new(content))
    } else {
        factory
    };
    Ok(PreparedInput {
        acquisition: capture.acquisition_id.clone(),
        expected: Some(capture.clone()),
        factory: Some(factory),
        observation,
    })
}

fn observed(
    ctx: &ImportJobContext<'_>,
    source: &DataSource,
    acquisition: &AcquisitionId,
    observation: CatalogObservation,
) -> Result<PreparedInput, NativeCatalogError> {
    AcquisitionId::new(acquisition.0.clone())
        .map_err(|_| NativeCatalogError::AcquisitionIdentity)?;
    let factory = if matches!(
        source.kind,
        DataSourceKind::Raw
            | DataSourceKind::E01
            | DataSourceKind::LocalDisk
            | DataSourceKind::NestedRange
    ) {
        Some(runtime::open_factory(ctx, source)?)
    } else {
        None
    };
    let repo = SourceRevisionRepo::new(&*ctx.conn);
    let content = match &factory {
        Some(factory) => Some(block_observation(ctx, source, acquisition, factory)?),
        None => observation.revision_content(acquisition),
    };
    let expected = match content {
        Some(content) => {
            let reference = repo.bind(&ctx.case_id.0, &source.id.0, &content, false)?;
            Some(
                SourceCaptureRef::new(reference, acquisition.clone())
                    .map_err(|_| NativeCatalogError::SourceIdentity)?,
            )
        }
        None => existing_capture(ctx, source, acquisition)?,
    };
    Ok(PreparedInput {
        acquisition: acquisition.clone(),
        expected,
        factory,
        observation,
    })
}

fn block_observation(
    ctx: &ImportJobContext<'_>,
    source: &DataSource,
    acquisition: &AcquisitionId,
    factory: &SharedReaderFactory,
) -> Result<SourceRevisionContent, NativeCatalogError> {
    match source_revision::collection_revision_content(ctx, source, factory.as_ref(), acquisition)?
    {
        Some(content) => Ok(content),
        None => Ok(SourceRevisionContent::observed(
            acquisition.clone(),
            factory.logical_size(),
            factory.metadata_identity().map(str::to_owned),
        )),
    }
}

fn existing_capture(
    ctx: &ImportJobContext<'_>,
    source: &DataSource,
    acquisition: &AcquisitionId,
) -> Result<Option<SourceCaptureRef>, NativeCatalogError> {
    match SourceRevisionRepo::new(&*ctx.conn).find_current(&ctx.case_id.0, &source.id.0)? {
        Some((reference, content)) => {
            if content.acquisition_id != *acquisition {
                return Err(NativeCatalogError::AcquisitionIdentity);
            }
            SourceCaptureRef::new(reference, acquisition.clone())
                .map(Some)
                .map_err(|_| NativeCatalogError::SourceIdentity)
        }
        None => Ok(None),
    }
}
