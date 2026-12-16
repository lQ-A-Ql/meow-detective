use super::emulation_resources::ResolvedInput;
use super::{emulation::inspect_preflight, EmulationPlanError};
use domain::emulation::EmulationPreflight as EmulationPreflightDto;
use domain::{CaseId, DataSourceId};
use moka::sync::Cache;
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use persistence_sqlite::{CaseReadAccess, CaseReadSession};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        LazyLock,
    },
};

#[derive(Clone, Hash, PartialEq, Eq)]
struct Identity {
    case: String,
    source: String,
    root: PathBuf,
    generation: PathBuf,
    manifest: String,
    platform: String,
    kind: String,
    epoch: u64,
    media_identity: Vec<String>,
}

static EPOCH: AtomicU64 = AtomicU64::new(0);
#[derive(Clone)]
pub struct Facts {
    pub preflight: EmulationPreflightDto,
    pub guest: Option<super::LinuxGuestProfile>,
    pub(super) media: Vec<(domain::structure::SourceBinding, u64)>,
}
static CACHE: LazyLock<Cache<Identity, Facts>> = LazyLock::new(|| Cache::new(32));

pub fn clear_emulation_preflight_cache() {
    EPOCH.fetch_add(1, Ordering::AcqRel);
    CACHE.invalidate_all();
}

fn identity(
    conn: &impl CaseReadAccess,
    root: &Path,
    case: &CaseId,
    source: &DataSourceId,
    input: &ResolvedInput,
) -> Result<Identity, EmulationPlanError> {
    source_kernel::source_db::resolve_ready_source_platform(conn, case, source)
        .map_err(|error| EmulationPlanError::SourceNotReady(error.to_string()))?;
    let repo = DataSourceRepo::new(conn);
    input.scope.validate_full()?;
    let mut media_identity = vec![input.scope.fingerprint().to_owned()];
    if let Some(plan) = &input.plan {
        for medium in &plan.media {
            medium.scope.validate_full()?;
            media_identity.push(medium.scope.fingerprint().to_owned());
        }
    }
    let generation = persistence_source::control::current_source_generation_root(root, source)?;
    let manifest = persistence_source::store::source_generation_manifest_digest(&generation)
        .map_err(|error| EmulationPlanError::Catalog(error.to_string()))?;
    Ok(Identity {
        case: case.0.clone(),
        source: source.0.clone(),
        root: root.canonicalize()?,
        generation,
        manifest,
        kind: input.source.kind.to_string(),
        platform: repo
            .find_storage(source)?
            .expect("ready source metadata")
            .platform,
        epoch: EPOCH.load(Ordering::Acquire),
        media_identity,
    })
}

pub(super) fn prepare_resolved(
    conn: &impl CaseReadAccess,
    root: &Path,
    case: &CaseId,
    input: &ResolvedInput,
) -> Result<Facts, EmulationPlanError> {
    let source = &input.source.id;
    let key = identity(conn, root, case, source, input)?;
    let result = CACHE.try_get_with(key.clone(), || {
        let started = std::time::Instant::now();
        let result = inspect_preflight(conn, root, case, input)?;
        if identity(conn, root, case, source, input)? != key {
            return Err(EmulationPlanError::SourceNotReady("source changed during preflight".into()));
        }
        tracing::info!(case_id = %case.0, data_source_id = %source.0, elapsed_ms = started.elapsed().as_millis() as u64, "Emulation preflight computed");
        Ok(result)
    }).map_err(EmulationPlanError::Preflight)?;
    if identity(conn, root, case, source, input)? != key {
        CACHE.invalidate(&key);
        return Err(EmulationPlanError::SourceNotReady(
            "source changed during preflight".into(),
        ));
    }
    Ok(result)
}

pub(super) fn read(
    conn: &mut CaseReadSession,
    root: &Path,
    case: &CaseId,
    source: &DataSourceId,
) -> Result<EmulationPreflightDto, EmulationPlanError> {
    Ok(super::EmulationService::new(conn, root, case)
        .preflight(source)?
        .preflight)
}
