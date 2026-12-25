use persistence_sqlite::CaseReadAccess;
use std::{path::Path, sync::atomic::AtomicBool};

use ceph_reconstruction::ceph_reconstruction::{
    discover_rbd_image_from_case_storage, discover_rbd_images_from_case_storage,
    InventoryCoverageReport, RadosReplicaSource, RbdImageDescriptor, RbdReplicaPolicy,
};
use domain::{CaseId, CephScopeId, DataSourceId};
use persistence_sqlite::repositories::CephRbdReplicaRecord;

use super::{
    materialization::{materialize_one_rbd_source, RbdMaterializationContext},
    DerivedSourceError, DerivedSourceResult, MaterializedRbdSource,
};

pub struct AuthorizedRbdInputs {
    pub replicas: Vec<RadosReplicaSource>,
    pub replica_records: Vec<CephRbdReplicaRecord>,
    pub descriptors: Vec<RbdImageDescriptor>,
}

pub fn load_rbd_inputs(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    case_id: &CaseId,
    sources: &[DataSourceId],
    cancel: &AtomicBool,
) -> DerivedSourceResult<AuthorizedRbdInputs> {
    super::ensure_not_cancelled(cancel)?;
    if sources.is_empty() {
        return Err(DerivedSourceError::IncompleteScope);
    }
    let (replicas, replica_records) =
        super::replicas::load_cluster_replicas(connection, root, case_id, sources, cancel)?;
    if replicas.len() != sources.len() {
        return Err(DerivedSourceError::IncompleteScope);
    }
    let descriptors = discover_rbd_images_from_case_storage(root, &replicas)
        .map_err(|error| DerivedSourceError::Reconstruction(error.to_string()))?;
    Ok(AuthorizedRbdInputs {
        replicas,
        replica_records,
        descriptors,
    })
}

pub fn load_rbd_input_for_image(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    case_id: &CaseId,
    sources: &[DataSourceId],
    image_id: &str,
    cancel: &AtomicBool,
) -> DerivedSourceResult<AuthorizedRbdInputs> {
    super::ensure_not_cancelled(cancel)?;
    if sources.is_empty() {
        return Err(DerivedSourceError::IncompleteScope);
    }
    let (replicas, replica_records) =
        super::replicas::load_cluster_replicas(connection, root, case_id, sources, cancel)?;
    if replicas.len() != sources.len() {
        return Err(DerivedSourceError::IncompleteScope);
    }
    let descriptor = discover_rbd_image_from_case_storage(root, &replicas, image_id)
        .map_err(|error| DerivedSourceError::Reconstruction(error.to_string()))?;
    Ok(AuthorizedRbdInputs {
        replicas,
        replica_records,
        descriptors: descriptor.into_iter().collect(),
    })
}

pub struct AuthorizedRbdMaterialization<'a> {
    pub connection: &'a mut persistence_sqlite::CaseWriteSession,
    pub root: &'a Path,
    pub case_id: &'a CaseId,
    pub scope_id: &'a CephScopeId,
    pub inputs: &'a AuthorizedRbdInputs,
    pub descriptor: &'a RbdImageDescriptor,
    pub policy: &'a RbdReplicaPolicy,
    pub coverage: &'a InventoryCoverageReport,
    pub guard: &'a crate::cluster_service::PublicationGuard<'a>,
    pub cancel: &'a AtomicBool,
    pub deadline_unix_ms: Option<u64>,
}

pub fn materialize_rbd_source_from_inputs(
    request: AuthorizedRbdMaterialization<'_>,
) -> DerivedSourceResult<MaterializedRbdSource> {
    super::ensure_not_cancelled(request.cancel)?;
    (request.guard)(request.connection.read())?;
    if !request.coverage.is_complete()
        || request.coverage.policy != *request.policy
        || !request.inputs.descriptors.contains(request.descriptor)
    {
        return Err(DerivedSourceError::IncompleteScope);
    }
    request
        .policy
        .validate_for_pool(request.descriptor.metadata.data_pool_id)
        .map_err(|error| DerivedSourceError::Reconstruction(error.to_string()))?;
    materialize_one_rbd_source(
        RbdMaterializationContext {
            case_conn: request.connection,
            case_root: request.root,
            case_id: request.case_id,
            ceph_scope_id: &request.scope_id.0,
            replicas: &request.inputs.replicas,
            replica_records: &request.inputs.replica_records,
            policy: request.policy,
            cancel_token: request.cancel,
            deadline_unix_ms: request.deadline_unix_ms,
            publication_guard: Some(request.guard),
        },
        request.descriptor.clone(),
    )
}

pub fn validate_rbd_registration(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    source_id: &DataSourceId,
    scope_id: &str,
    inputs: &AuthorizedRbdInputs,
    descriptor: &RbdImageDescriptor,
    policy: &RbdReplicaPolicy,
) -> DerivedSourceResult<String> {
    use super::materialization::registration::{build_data_source, validate_existing_registration};
    let expected_id = super::derived_data_source_id(scope_id, &descriptor.metadata.id)?;
    if expected_id != *source_id {
        return Err(DerivedSourceError::InconsistentState(
            "RBD output source does not identify the requested native image".into(),
        ));
    }
    let control = persistence_source::control::open_registered_source_db_read_only(
        connection, root, source_id,
    )?;
    let case_id =
        persistence_sqlite::repositories::DataSourceRepo::new(connection).case_id(source_id)?;
    let source = persistence_source::repositories::DataSourceRepo::new(&control)
        .find_by_case(&case_id)?
        .into_iter()
        .find(|source| source.id == *source_id)
        .ok_or_else(|| {
            DerivedSourceError::InconsistentState("RBD source metadata is missing".into())
        })?;
    validate_existing_registration(
        connection,
        scope_id,
        &source,
        &build_data_source(scope_id, source_id, descriptor),
        descriptor,
        &inputs.replica_records,
        policy,
    )
}
