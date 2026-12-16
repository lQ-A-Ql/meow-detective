use std::{path::Path, sync::Arc};

use domain::{
    structure::{SourceBinding, SourceRevisionRef},
    CaseId, DataSource, DataSourceId, DataSourceKind,
};
use evidence_block::{BlockProvider, EvidenceReaderBlockProvider};
use evidence_emulation::ParentIdentity;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::CaseReadSession;
use source_kernel::source_runtime::binding_for_scope;
use source_kernel::source_runtime::SourceReadScope;

use super::{
    emulation_media::EmulationMediaPlan, EmulationPlanError, EmulationPreflightFacts,
    PreparedEmulationParent,
};

pub struct EmulationService<'a> {
    connection: &'a mut CaseReadSession,
    root: &'a Path,
    case: &'a CaseId,
}

pub struct PreparedEmulationMedium {
    source: DataSource,
    scope: SourceReadScope,
    source_logical_length: u64,
    parent: PreparedEmulationParent,
}

pub struct PreparedEmulationResources {
    scope: SourceReadScope,
    facts: EmulationPreflightFacts,
    selected: DataSource,
    media: Vec<PreparedEmulationMedium>,
}

pub(super) struct ResolvedInput {
    pub source: DataSource,
    pub scope: SourceReadScope,
    pub plan: Option<EmulationMediaPlan>,
}

impl PreparedEmulationMedium {
    pub fn source_id(&self) -> &DataSourceId {
        &self.source.id
    }

    pub fn source_path(&self) -> &Path {
        &self.source.source_path
    }

    pub fn revision(&self) -> &SourceRevisionRef {
        self.scope.source()
    }

    pub fn binding(&self) -> SourceBinding {
        binding_for_scope(&self.scope)
    }

    pub fn source_logical_length(&self) -> u64 {
        self.source_logical_length
    }

    pub fn parent(&self) -> &PreparedEmulationParent {
        &self.parent
    }
}

impl PreparedEmulationResources {
    pub fn validate(&self) -> Result<(), EmulationPlanError> {
        self.scope.validate_full()?;
        for medium in &self.media {
            medium.scope.validate_full()?;
        }
        Ok(())
    }

    pub fn facts(&self) -> &EmulationPreflightFacts {
        &self.facts
    }

    pub fn selected(&self) -> &DataSource {
        &self.selected
    }

    pub fn media(&self) -> &[PreparedEmulationMedium] {
        &self.media
    }

    pub fn dependencies(&self) -> &[SourceRevisionRef] {
        self.scope.dependencies()
    }

    pub fn binding(&self) -> SourceBinding {
        binding_for_scope(&self.scope)
    }

    pub fn single_parent(&self) -> Result<&PreparedEmulationParent, EmulationPlanError> {
        if self.facts.preflight.media_plan.is_some() || self.media.len() != 1 {
            return Err(EmulationPlanError::Unsupported(
                "emulation source requires multiple media".into(),
            ));
        }
        Ok(&self.media[0].parent)
    }
}

impl<'a> EmulationService<'a> {
    pub fn new(connection: &'a mut CaseReadSession, root: &'a Path, case: &'a CaseId) -> Self {
        Self {
            connection,
            root,
            case,
        }
    }

    pub fn preflight(
        &mut self,
        source: &DataSourceId,
    ) -> Result<EmulationPreflightFacts, EmulationPlanError> {
        let input = self.resolve(source)?;
        self.inspect(&input)
    }

    pub fn prepare(
        &mut self,
        source: &DataSourceId,
        recovery_available: bool,
    ) -> Result<PreparedEmulationResources, EmulationPlanError> {
        let input = self.resolve(source)?;
        let facts = self.inspect(&input)?;
        let media = match &input.plan {
            Some(plan) => self.composed_media(plan, &facts)?,
            None => {
                let reader = super::emulation_media_reader::open_for_scope(
                    self.connection,
                    self.root,
                    self.case,
                    &input.source,
                    &input.scope,
                )?;
                let provider: Arc<dyn BlockProvider> =
                    Arc::new(EvidenceReaderBlockProvider::new(reader));
                let fingerprint = hex::decode(input.scope.fingerprint())
                    .map_err(|error| EmulationPlanError::Catalog(error.to_string()))?;
                let digest = fingerprint.try_into().map_err(|_| {
                    EmulationPlanError::Catalog("invalid emulation source fingerprint".into())
                })?;
                let parent = PreparedEmulationParent {
                    identity: ParentIdentity::new(provider.len(), digest)?,
                    provider,
                    source_volume: None,
                    derived_ntfs: None,
                };
                let source_logical_length = parent.identity.logical_length();
                let parent = super::emulation_parent::prepare_parent_layout(
                    parent,
                    facts.preflight.direct_volume.as_ref(),
                    recovery_available,
                )?;
                vec![PreparedEmulationMedium {
                    source: input.source.clone(),
                    scope: input.scope.clone(),
                    source_logical_length,
                    parent,
                }]
            }
        };
        let resources = PreparedEmulationResources {
            scope: input.scope,
            facts,
            selected: input.source,
            media,
        };
        resources.validate()?;
        Ok(resources)
    }

    fn inspect(
        &self,
        input: &ResolvedInput,
    ) -> Result<EmulationPreflightFacts, EmulationPlanError> {
        super::preflight_cache::prepare_resolved(self.connection, self.root, self.case, input)
    }

    fn resolve(&mut self, source: &DataSourceId) -> Result<ResolvedInput, EmulationPlanError> {
        let root = self.root;
        let case = self.case;
        let input = self.connection.with_read_snapshot(|snapshot| {
            let source = DataSourceRepo::new(snapshot)
                .find_by_id(case, source)?
                .ok_or_else(|| EmulationPlanError::NotFound("emulation source".into()))?;
            let reference = SourceRevisionRepo::new(snapshot)
                .current(&case.0, &source.id.0)?
                .0;
            let plan = (source.kind == DataSourceKind::LvmLogicalVolume)
                .then(|| {
                    super::emulation_media::resolve_media(
                        snapshot,
                        root,
                        case,
                        source.clone(),
                        reference.clone(),
                    )
                })
                .transpose()?;
            let scope =
                evidence_access::source_runtime::media::catalog_scope(snapshot, root, &reference)?;
            if plan
                .as_ref()
                .is_some_and(|plan| plan.dependencies != scope.dependencies())
            {
                return Err(EmulationPlanError::SourceNotReady(
                    "emulation media dependencies changed".into(),
                ));
            }
            Ok::<_, EmulationPlanError>(ResolvedInput {
                source,
                scope,
                plan,
            })
        })?;
        input.scope.validate_full()?;
        Ok(input)
    }

    fn composed_media(
        &self,
        plan: &EmulationMediaPlan,
        facts: &EmulationPreflightFacts,
    ) -> Result<Vec<PreparedEmulationMedium>, EmulationPlanError> {
        let expected = facts.preflight.media_plan.as_ref().ok_or_else(|| {
            EmulationPlanError::Catalog("composed preflight has no media plan".into())
        })?;
        if !expected.blockers.is_empty() {
            return Err(EmulationPlanError::Unsupported(format!(
                "derived boot prerequisites: {}",
                expected.blockers.join(", ")
            )));
        }
        if expected.media.len() != plan.media.len()
            || facts.media.len() != plan.media.len()
            || facts.preflight.data_source_id != plan.selected.id.0
            || !matches!(expected.firmware.as_str(), "bios" | "efi")
            || expected
                .boot_data_source_id
                .as_ref()
                .is_none_or(|boot| !plan.media.iter().any(|medium| medium.source.id.0 == *boot))
        {
            return Err(EmulationPlanError::SourceNotReady(
                "preflight media changed".into(),
            ));
        }
        let mut ordered = plan.media.iter().collect::<Vec<_>>();
        ordered.sort_by_key(|medium| {
            (
                Some(&medium.source.id.0) != expected.boot_data_source_id.as_ref(),
                medium.source.id.0.clone(),
            )
        });
        let mut media = Vec::with_capacity(ordered.len());
        for (index, medium) in ordered.into_iter().enumerate() {
            let source = &medium.source;
            let reference = medium.scope.source();
            let parent = super::emulation_media_reader::prepare_media_parent(
                self.connection,
                self.root,
                self.case,
                source,
                &medium.scope,
            )?;
            let actual = &expected.media[index];
            if actual.data_source_id != source.id.0
                || actual.name != source.name
                || actual.source_revision != reference.revision
                || actual.logical_bytes != parent.identity.logical_length()
                || actual.kind != source.kind.to_string()
                || facts.media[index]
                    != (
                        binding_for_scope(&medium.scope),
                        parent.identity.logical_length(),
                    )
            {
                return Err(EmulationPlanError::SourceNotReady(
                    "preflight media changed".into(),
                ));
            }
            media.push(PreparedEmulationMedium {
                source: source.clone(),
                scope: medium.scope.clone(),
                source_logical_length: parent.identity.logical_length(),
                parent,
            });
        }
        Ok(media)
    }
}
