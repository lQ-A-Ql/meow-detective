use std::{
    cell::RefCell,
    collections::BTreeSet,
    path::Path,
    sync::{Arc, Mutex},
};

use domain::structure::{
    canonical_identity_digest, ActivitySubject, CapabilityKind, SourceCaptureRef,
    StructureAttemptRef, StructureStage,
};
use persistence_sqlite::repositories::{
    catalog_publication_repo::CatalogPublicationRepo, datasource_repo::DataSourceRepo,
    source_revision_repo::SourceRevisionRepo, storage_object_repo::StorageObjectRepo,
};
use serde::{Deserialize, Serialize};
use source_kernel::source_runtime::snapshot_analysis::SnapshotAnalysisSession;

use super::super::{
    ActivityDefinition, ActivityOutput, ActivityProof, BindingContext, BindingDecision,
    ExecutableDescriptor, ExecutionContext, NativeActivityResult, RuntimeError, StructureOperation,
};
use super::{DerivedPublicationResult, NativePlanReference, NativeState, NativeStoragePlan};

pub(super) struct MaterializeOperation {
    pub state: Arc<Mutex<NativeState>>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Parameters {
    plan_capability_id: String,
    fingerprint: String,
}

impl StructureOperation for MaterializeOperation {
    fn descriptor(&self) -> ExecutableDescriptor {
        super::binding::descriptor(
            CapabilityKind::MemberMetadata,
            "materialize-native-plan",
            "native-derived-plan",
            StructureStage::AtomicPublication,
        )
    }

    fn bind(&self, context: &BindingContext<'_>) -> Result<BindingDecision, RuntimeError> {
        if !super::binding::needs_discovery(context) {
            return Ok(BindingDecision::NotMatched);
        }
        let state = self.state.lock().map_err(|_| super::state_error())?;
        let (plan, producer) = state
            .plans
            .get(&context.changed.capability.id)
            .ok_or(RuntimeError::InvalidDefinition)?;
        let mut definition = super::binding::definition(
            self.descriptor(),
            ActivitySubject::Source {
                capture: plan.parents[0].capture.clone(),
            },
            &context.changed.scope_id,
            &plan.parents,
            BTreeSet::from([producer.clone()]),
            serde_json::to_value(Parameters {
                plan_capability_id: context.changed.capability.id.clone(),
                fingerprint: plan.fingerprint.clone(),
            })
            .map_err(|_| RuntimeError::InvalidDefinition)?,
        )?;
        definition
            .work
            .input_capability_versions
            .insert(context.changed.capability.id.clone());
        definition.work.version_witness_sha256 =
            canonical_identity_digest("native-materialization-plan-v1", plan)?;
        Ok(BindingDecision::Bound(vec![definition]))
    }

    fn execute(
        &self,
        activity: &ActivityDefinition,
        context: &ExecutionContext<'_>,
    ) -> Result<ActivityOutput, RuntimeError> {
        let parameters: Parameters = serde_json::from_value(activity.parameters.clone())
            .map_err(|_| RuntimeError::InvalidDefinition)?;
        let plan = self
            .state
            .lock()
            .map_err(|_| super::state_error())?
            .plans
            .get(&parameters.plan_capability_id)
            .map(|(plan, _)| plan.clone())
            .filter(|plan| plan.fingerprint == parameters.fingerprint)
            .ok_or(RuntimeError::InvalidDefinition)?;
        super::inputs::validate_proofs(&plan.parents, activity, context)?;
        let writer = persistence_sqlite::open_existing(&context.case_root.join("app.db"))?;
        context.require_running_activity(&writer, activity)?;
        super::inputs::validate_plan_parents(&writer, &plan)?;
        let guards = activity
            .work
            .input_capability_versions
            .iter()
            .map(|id| {
                context
                    .input_proofs
                    .get(id)
                    .map(|proof| proof.publication_guard())
                    .ok_or(RuntimeError::InvalidDefinition)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let _fence = source_kernel::source_runtime::lease::SourcePublicationFence::for_guards(
            &writer, guards,
        )
        .map_err(super::super::proof_state::classify)?;
        let source = materialize(&writer, &plan, activity, context)?;
        context.require_running_activity(&writer, activity)?;
        let result = published_result(&writer, context, &source, plan)?;
        let capture = &result.capture;
        result.validate_stored(&writer, context.case_root, context.cancel)?;
        let scope = evidence_access::structure_access::acquire_registered_scope(
            &writer,
            context.case_root,
            &capture.source,
        )
        .map_err(super::validation::access_error)?;
        let payload = serde_json::to_value(&result).map_err(|_| RuntimeError::InvalidOutput)?;
        super::super::analysis::validate_output_budget(
            &payload,
            context.request.resource_policy.page_bytes,
        )?;
        let proof = SnapshotAnalysisSession::acquire_for_scope(
            scope,
            activity
                .subject
                .identity()
                .map_err(|_| RuntimeError::InvalidDefinition)?,
            activity.work.input_capability_versions.clone(),
            StructureAttemptRef {
                attempt_id: context.owner.attempt_id.clone(),
                owner: context.owner.owner_id.clone(),
            },
            activity.work.adapter_id.clone(),
            activity.work.policy_version.clone(),
        )?
        .seal(&payload)?;
        let capabilities = super::materialization_capabilities::expected_capabilities(
            &result,
            &activity.scope_id,
        )?;
        let output = ActivityOutput {
            proof: Arc::new(ActivityProof::Snapshot(Box::new(proof))),
            capabilities,
            target_results: vec![],
            analysis: None,
            read_plan: None,
            native: Some(NativeActivityResult::Derived(result)),
        };
        self.restore(activity, &output, context)?;
        Ok(output)
    }

    fn restore(
        &self,
        activity: &ActivityDefinition,
        output: &ActivityOutput,
        _context: &ExecutionContext<'_>,
    ) -> Result<(), RuntimeError> {
        let Some(NativeActivityResult::Derived(result)) = &output.native else {
            return Err(RuntimeError::InvalidOutput);
        };
        let parameters: Parameters = serde_json::from_value(activity.parameters.clone())
            .map_err(|_| RuntimeError::InvalidDefinition)?;
        if parameters.fingerprint != result.plan.fingerprint {
            return Err(RuntimeError::InvalidOutput);
        }
        let producer = activity
            .dependencies
            .iter()
            .next()
            .ok_or(RuntimeError::InvalidDefinition)?;
        self.state
            .lock()
            .map_err(|_| super::state_error())?
            .plans
            .insert(
                parameters.plan_capability_id,
                (result.plan.clone(), producer.clone()),
            );
        Ok(())
    }
}

fn materialize(
    writer: &rusqlite::Connection,
    plan: &NativePlanReference,
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
) -> Result<domain::DataSource, RuntimeError> {
    let inputs = plan
        .parents
        .iter()
        .map(|parent| parent.capture.source.clone())
        .collect::<Vec<_>>();
    let case = domain::CaseId(context.request.case_id.clone());
    let publication_error = RefCell::new(None);
    let guard = |connection: &rusqlite::Connection| {
        context
            .require_running_activity(connection, activity)
            .map(|_| ())
            .map_err(|error| {
                *publication_error.borrow_mut() = Some(error);
                persistence_source::publication::catalog_publication::StructurePublicationError::Validation(
                    "Structure publication authorization changed".into(),
                )
            })
    };
    let outcome = match &plan.plan {
        NativeStoragePlan::Md(native) => {
            source_reconstruction::cluster_service::materialize_mdraid_array_with_guard(
                writer,
                context.case_root,
                &case,
                native,
                &inputs,
                context.cancel,
                Some(&guard),
                context.request.resource_policy.deadline_unix_ms,
            )
            .map_err(super::validation::md_error)
        }
        NativeStoragePlan::Lvm(native) => {
            source_reconstruction::cluster_service::materialize_lvm_volume_with_guard(
                writer,
                context.case_root,
                &case,
                native,
                &inputs,
                context.cancel,
                Some(&guard),
                context.request.resource_policy.deadline_unix_ms,
            )
            .map_err(super::validation::lvm_error)
        }
        NativeStoragePlan::Btrfs(native) => {
            source_reconstruction::cluster_service::materialize_btrfs_pool_with_guard(
                writer,
                context.case_root,
                &case,
                native,
                &inputs,
                context.cancel,
                Some(&guard),
                context.request.resource_policy.deadline_unix_ms,
            )
            .map_err(super::validation::btrfs_error)
        }
    };
    if let Some(error) = publication_error.into_inner() {
        return Err(error);
    }
    outcome
}

fn published_result(
    writer: &rusqlite::Connection,
    context: &ExecutionContext<'_>,
    source: &domain::DataSource,
    plan: NativePlanReference,
) -> Result<DerivedPublicationResult, RuntimeError> {
    let (revision, content) =
        SourceRevisionRepo::new(writer).current(&context.request.case_id, &source.id.0)?;
    let capture = SourceCaptureRef::new(revision, content.acquisition_id)
        .map_err(|_| RuntimeError::InvalidOutput)?;
    let storage = DataSourceRepo::new(writer)
        .find_storage(&source.id)?
        .ok_or(RuntimeError::InvalidOutput)?;
    let platform = domain::DataSourcePlatform::from_storage_str(Some(&storage.platform))
        .map_err(|_| RuntimeError::InvalidOutput)?;
    let version = StorageObjectRepo::new(writer)
        .version_for_source(&context.request.case_id, &source.id.0)?
        .ok_or(RuntimeError::InvalidOutput)?;
    let publication = CatalogPublicationRepo::new(writer)
        .find(&source.id)?
        .filter(|publication| publication.state == "published")
        .ok_or(RuntimeError::InvalidOutput)?;
    let native =
        persistence_source::runtime::open_source_read_only(context.case_root, &source.id.0)
            .and_then(|native| native.catalog_handle(&source.id.0))
            .map_err(super::validation::native_error)?;
    let manifest = native
        .verified_catalog_manifest(&source.id.0, context.cancel)
        .map_err(super::validation::native_error)?;
    let namespace = if matches!(plan.plan, NativeStoragePlan::Btrfs(_)) {
        Some(
            import_core::native_catalog_service::published_namespace_locator(
                context.case_root,
                &capture.source,
                context.request.resource_policy.page_rows,
                context.request.resource_policy.page_bytes,
            )
            .map_err(super::validation::native_error)?,
        )
    } else {
        None
    };
    Ok(DerivedPublicationResult {
        platform: platform.as_storage_str().into(),
        capture: capture.clone(),
        logical_size: content.logical_size,
        parents: plan.parents.clone(),
        version,
        publication: publication.into(),
        manifest,
        plan,
        namespace,
    })
}

pub(super) fn validate_publication(
    result: &DerivedPublicationResult,
    connection: &rusqlite::Connection,
    root: &Path,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<(), RuntimeError> {
    super::validation::current_capture(connection, &result.capture)?;
    super::inputs::validate_plan_parents(connection, &result.plan)?;
    let source = &result.capture.source;
    let revisions = SourceRevisionRepo::new(connection);
    let (_, content) = revisions.current(&source.case_id, &source.source_id)?;
    if content.logical_size != result.logical_size
        || content.metadata_identity.as_deref() != Some(result.version.id.0.as_str())
    {
        return Err(RuntimeError::InvalidOutput);
    }
    let mut expected = result
        .parents
        .iter()
        .map(|parent| parent.capture.source.clone())
        .collect::<Vec<_>>();
    let mut registered = revisions.inputs(&source.case_id, &source.source_id)?;
    let mut version_parents = result.version.parent_source_revisions.clone();
    for parents in [&mut expected, &mut registered, &mut version_parents] {
        parents.sort_by(|a, b| a.source_id.cmp(&b.source_id));
    }
    if expected.is_empty()
        || expected != registered
        || expected != version_parents
        || result.version.derived_source_id != source.source_id
        || result.version.mapping_sha256 != result.plan.fingerprint
        || result.plan.fingerprint != result.plan.plan.fingerprint()?
    {
        return Err(RuntimeError::InvalidOutput);
    }
    let id = domain::DataSourceId(source.source_id.clone());
    let storage = DataSourceRepo::new(connection)
        .find_storage(&id)?
        .ok_or(RuntimeError::InvalidOutput)?;
    let platform = domain::DataSourcePlatform::from_storage_str(Some(&storage.platform))
        .map_err(|_| RuntimeError::InvalidOutput)?;
    if platform.as_storage_str() != result.platform {
        return Err(RuntimeError::InvalidOutput);
    }
    if StorageObjectRepo::new(connection)
        .version_by_id(&source.case_id, &result.version.id.0)?
        .as_ref()
        != Some(&result.version)
    {
        return Err(RuntimeError::InvalidOutput);
    }
    let path = DataSourceRepo::new(connection).source_path(&id)?;
    validate_descriptor(&result.plan.plan, Path::new(&path))?;
    persistence_source::publication::catalog_publication::verify_registered_catalog(
        connection,
        root,
        &domain::CaseId(source.case_id.clone()),
        &id,
    )
    .map_err(super::validation::native_error)?;
    let publication = CatalogPublicationRepo::new(connection)
        .find(&id)?
        .filter(|publication| publication.state == "published")
        .ok_or(RuntimeError::InvalidOutput)?;
    if super::NativeCatalogPublication::from(publication) != result.publication {
        return Err(RuntimeError::InvalidOutput);
    }
    let native = persistence_source::runtime::open_source_read_only(root, &id.0)
        .and_then(|native| native.catalog_handle(&id.0))
        .map_err(super::validation::native_error)?;
    if native
        .verified_catalog_manifest(&id.0, cancel)
        .map_err(super::validation::native_error)?
        != result.manifest
    {
        return Err(RuntimeError::InvalidOutput);
    }
    match (&result.plan.plan, &result.namespace) {
        (NativeStoragePlan::Btrfs(_), Some(locator)) if locator.source == result.capture.source => {
            locator
                .open(root)
                .map_err(super::validation::native_error)?
                .validate_current()
                .map_err(super::validation::native_error)?;
        }
        (NativeStoragePlan::Md(_) | NativeStoragePlan::Lvm(_), None) => {}
        _ => return Err(RuntimeError::InvalidOutput),
    }
    Ok(())
}

fn validate_descriptor(plan: &NativeStoragePlan, path: &Path) -> Result<(), RuntimeError> {
    let actual = match plan {
        NativeStoragePlan::Md(_) => evidence_access::mdraid::read_mdraid_descriptor(path)
            .map(NativeStoragePlan::Md)
            .map_err(super::validation::md_error)?,
        NativeStoragePlan::Lvm(_) => evidence_access::lvm::read_lvm_descriptor(path)
            .map(NativeStoragePlan::Lvm)
            .map_err(super::validation::lvm_error)?,
        NativeStoragePlan::Btrfs(_) => evidence_access::btrfs_pool::read_descriptor(path)
            .map(NativeStoragePlan::Btrfs)
            .map_err(super::validation::btrfs_error)?,
    };
    if &actual != plan {
        return Err(RuntimeError::InvalidOutput);
    }
    Ok(())
}
