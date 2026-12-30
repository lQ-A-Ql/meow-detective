use std::collections::BTreeSet;

use domain::structure::canonical_blake3;
use domain::structure::{
    canonical_identity, ActivitySubject, CapabilityIntegrity, CapabilityKind, CapabilityRef,
    CoverageContext, KeyBoundary, KeyCoverage, KeyOrdering, NamespaceCoverage, NamespaceOrdering,
    NamespaceQuery, NativeKeyRange, OrderingRequirement, SourceCaptureRef, SourceRevisionRef,
    StructureGoal, TargetCoverage, TargetSelector, VersionBoundary, VersionSelection, WorkIdentity,
};
use persistence_sqlite::repositories::SourceRevisionRepo;
use serde::{Deserialize, Serialize};

use super::super::{
    analysis_pages::GuestInputPage, frontier::CapabilityEntry, ActivityDefinition, BindingContext,
    BindingDecision, ExecutableDescriptor, RuntimeError,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerAnalysisProfile {
    CephOsdMetadata,
    CephFsNamespace,
    KubernetesMetadata,
    GuestLinuxArtifacts,
}

impl LayerAnalysisProfile {
    pub(crate) fn version(self) -> &'static str {
        match self {
            Self::KubernetesMetadata => "kubernetes-metadata-v2",
            Self::GuestLinuxArtifacts => "layer-analysis-v2",
            Self::CephOsdMetadata | Self::CephFsNamespace => "layer-analysis-v1",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::CephOsdMetadata => "ceph-osd-metadata",
            Self::CephFsNamespace => "cephfs-namespace",
            Self::KubernetesMetadata => "kubernetes-metadata",
            Self::GuestLinuxArtifacts => "guest-linux-artifacts",
        }
    }

    pub(in crate::structure_runtime) fn input_kind(self) -> CapabilityKind {
        match self {
            Self::CephOsdMetadata => CapabilityKind::MemberMetadata,
            Self::CephFsNamespace | Self::GuestLinuxArtifacts => CapabilityKind::Namespace,
            Self::KubernetesMetadata => CapabilityKind::ResourceRecords,
        }
    }

    pub(super) fn requirements(self, view_id: &str) -> Vec<super::super::AnalysisInputRequirement> {
        self.required_capability_kinds()
            .into_iter()
            .map(|kind| super::super::AnalysisInputRequirement {
                kind,
                native_role: format!("{}:{view_id}", self.id()),
                minimum_integrity: super::super::MinimumIntegrity::Observed,
            })
            .collect()
    }

    pub(in crate::structure_runtime) fn required_capability_kinds(
        self,
    ) -> BTreeSet<CapabilityKind> {
        match self {
            Self::CephOsdMetadata => {
                BTreeSet::from([CapabilityKind::MemberMetadata, CapabilityKind::KvInventory])
            }
            Self::GuestLinuxArtifacts => {
                BTreeSet::from([CapabilityKind::Namespace, CapabilityKind::FileRange])
            }
            _ => BTreeSet::from([self.input_kind()]),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct AnalysisParameters {
    pub source: SourceRevisionRef,
    pub native_id: String,
    pub generation_identity: String,
    pub guest_page: Option<GuestInputPage>,
}

pub fn analysis_source_seeds(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &std::path::Path,
    capture: &SourceCaptureRef,
    scope_id: &str,
    profile: LayerAnalysisProfile,
    native_id: &str,
) -> Result<Vec<CapabilityEntry>, RuntimeError> {
    capture
        .validate()
        .map_err(|_| RuntimeError::InvalidDefinition)?;
    SourceRevisionRepo::new(connection).require_current(&capture.source)?;
    let (_, content) = SourceRevisionRepo::new(connection)
        .current(&capture.source.case_id, &capture.source.source_id)?;
    if content.acquisition_id != capture.acquisition_id || native_id.trim().is_empty() {
        return Err(RuntimeError::InvalidDefinition);
    }
    let generation = generation_identity(connection, root, &capture.source)?;
    let view_id = canonical_identity(
        "analysis-source-view-v1",
        &(capture, profile.id(), native_id, &generation),
    )?;
    let context = CoverageContext {
        view_id: view_id.clone(),
        native_namespace: profile.id().into(),
        version: VersionBoundary {
            adapter_id: profile.id().into(),
            native_kind: "published-generation".into(),
            native_value: generation,
            witness_digest: canonical_blake3("analysis-source-version-v1", capture)?,
        },
    };
    let target = selector(&context, native_id);
    let mut entries = Vec::new();
    for requirement in profile.requirements(&view_id) {
        if requirement.kind == CapabilityKind::FileRange {
            continue;
        }
        let coverage = seed_coverage(requirement.kind, &context, native_id, profile)?;
        entries.push(CapabilityEntry {
            capability: CapabilityRef::new(
                target
                    .identity()
                    .map_err(|_| RuntimeError::InvalidDefinition)?,
                view_id.clone(),
                requirement.kind,
                capture.source.revision,
                CapabilityIntegrity::Observed,
                coverage,
            )
            .map_err(|_| RuntimeError::InvalidOutput)?,
            scope_id: scope_id.into(),
            native_roles: BTreeSet::from([
                profile.id().into(),
                requirement.native_role,
                canonical_identity("registered-derived-capture-v1", capture)?,
            ]),
        });
    }
    Ok(entries)
}

fn seed_coverage(
    kind: CapabilityKind,
    context: &CoverageContext,
    native_id: &str,
    profile: LayerAnalysisProfile,
) -> Result<TargetCoverage, RuntimeError> {
    if kind == CapabilityKind::KvInventory {
        let range = NativeKeyRange {
            lower: KeyBoundary::UnboundedStart,
            upper: KeyBoundary::UnboundedEnd,
        };
        return Ok(TargetCoverage::Keys(KeyCoverage {
            context: context.clone(),
            ordering: KeyOrdering {
                comparator_id: "published-native-kv-inventory".into(),
                sort_key_encoding_id: "native-sort-key-witness".into(),
                witness_digest: context.version.witness_digest.clone(),
            },
            requested: vec![range.clone()],
            verified: vec![],
            tombstones: vec![],
            unknown: vec![range],
            unreadable: vec![],
        }));
    }
    Ok(TargetCoverage::Namespace(NamespaceCoverage {
        manifest: None,
        context: context.clone(),
        root_id: native_id.into(),
        query_blake3: canonical_blake3("analysis-query-v1", profile.id())?,
        ordering_id: "analysis-summary-v1".into(),
        pages: vec![],
    }))
}

pub(in crate::structure_runtime) fn generation_identity(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &std::path::Path,
    source: &SourceRevisionRef,
) -> Result<String, RuntimeError> {
    SourceRevisionRepo::new(connection).require_current(source)?;
    let native = persistence_source::runtime::open_source_read_only(root, &source.source_id)
        .map_err(|error| RuntimeError::Io(std::io::Error::other(error)))?;
    let manifest = native
        .catalog_handle(&source.source_id)
        .map_err(|_| RuntimeError::InvalidDefinition)?
        .generation_manifest(&source.source_id)
        .map_err(|_| RuntimeError::InvalidDefinition)?;
    Ok(canonical_identity(
        "analysis-input-generation-v1",
        &manifest,
    )?)
}

pub(super) fn bind(
    profile: LayerAnalysisProfile,
    descriptor: ExecutableDescriptor,
    context: &BindingContext<'_>,
) -> Result<BindingDecision, RuntimeError> {
    if !context.request.goals.contains(&StructureGoal::Analyze)
        || !super::super::goal_requirements::validate_analysis_profiles(
            &context.request.goals,
            &context.request.analysis_profiles,
        )?
        .layers
        .contains(&profile)
    {
        return Ok(BindingDecision::NotMatched);
    }
    if profile == LayerAnalysisProfile::GuestLinuxArtifacts {
        return super::guest_binding::bind(descriptor, context);
    }
    let entry = context.changed;
    let inputs = super::super::match_inputs(
        &entry.scope_id,
        &profile.requirements(&entry.capability.view_id),
        context.capabilities,
    )
    .map_err(|_| RuntimeError::InvalidDefinition)?;
    let TargetCoverage::Namespace(coverage) = &entry.capability.coverage else {
        return Err(RuntimeError::InvalidDefinition);
    };
    let capture = context
        .admitted_captures
        .values()
        .find(|capture| {
            canonical_identity(
                "analysis-source-view-v1",
                &(
                    capture,
                    profile.id(),
                    &coverage.root_id,
                    &coverage.context.version.native_value,
                ),
            )
            .is_ok_and(|view| view == entry.capability.view_id)
        })
        .ok_or(RuntimeError::InvalidDefinition)?;
    let target = selector(&coverage.context, &coverage.root_id);
    if !selected(context, capture, &target)? {
        return Ok(BindingDecision::NotMatched);
    }
    let mut output_coverage = coverage.clone();
    output_coverage.context.native_namespace = format!("analysis-results:{}", profile.id());
    output_coverage.query_blake3 = canonical_blake3("analysis-result-query-v1", &target)?;
    output_coverage.pages.clear();
    let definition = ActivityDefinition {
        work: WorkIdentity {
            operation_id: descriptor.operation_id,
            adapter_id: descriptor.adapter_id,
            adapter_version: descriptor.adapter_version,
            goal_id: profile.id().into(),
            input_capability_versions: inputs.capability_ids,
            selector_blake3: canonical_blake3("target-selector-v1", &target)?,
            version_witness_blake3: canonical_blake3("analysis-capability-v1", &entry.capability)?,
            scope_witness_digest: canonical_blake3("analysis-scope-v1", &entry.scope_id)?,
            ordering: OrderingRequirement::Unordered,
            policy_version: profile.version().into(),
        },
        stage: descriptor.stage,
        subject: ActivitySubject::Target { selector: target },
        scope_id: entry.scope_id.clone(),
        required_capabilities: profile.required_capability_kinds(),
        requested_coverage: Some(TargetCoverage::Namespace(output_coverage)),
        dependencies: BTreeSet::new(),
        parameters: serde_json::to_value(AnalysisParameters {
            source: capture.source.clone(),
            native_id: coverage.root_id.clone(),
            generation_identity: coverage.context.version.native_value.clone(),
            guest_page: None,
        })
        .map_err(|_| RuntimeError::InvalidDefinition)?,
    };
    if !inputs.missing.is_empty() {
        let capabilities = inputs.missing.iter().map(|input| input.kind).collect();
        let result = definition
            .failure_result(domain::structure::TargetFailure::MissingCapabilities { capabilities })?
            .ok_or(RuntimeError::InvalidDefinition)?;
        return Ok(BindingDecision::RequiresEvidence {
            candidate_id: canonical_identity(
                "layer-analysis-candidate-v1",
                &(profile.id(), &entry.capability.view_id),
            )?,
            prerequisites: inputs.missing,
            result: Box::new(result),
        });
    }
    Ok(BindingDecision::Bound(vec![definition]))
}

pub(super) fn selected(
    context: &BindingContext<'_>,
    capture: &SourceCaptureRef,
    target: &TargetSelector,
) -> Result<bool, RuntimeError> {
    let namespace = super::super::goal_requirements::selects_native_namespace(context, capture)?;
    let version = match &context.request.version_selection {
        VersionSelection::Current => true,
        VersionSelection::Exact { view_id } => {
            view_id == target.view_id()
                || (namespace
                    && context
                        .request
                        .targets
                        .iter()
                        .any(|target| target.view_id() == view_id))
        }
        VersionSelection::Historical { .. } | VersionSelection::Storage { .. } => false,
    };
    Ok(version
        && (context.request.targets.is_empty()
            || context.request.targets.contains(target) && context.target_selected(target)
            || namespace))
}

pub(super) fn selector(context: &CoverageContext, native_id: &str) -> TargetSelector {
    TargetSelector::Namespace {
        view_id: context.view_id.clone(),
        namespace_snapshot: context.version.native_value.clone(),
        root_id: native_id.into(),
        query: NamespaceQuery {
            filters: BTreeSet::new(),
            fields: BTreeSet::from(["native-summary".into()]),
            ordering: NamespaceOrdering::Native {
                ordering_id: "analysis-summary-v1".into(),
            },
            page_size: 1,
            cursor: None,
        },
    }
}
