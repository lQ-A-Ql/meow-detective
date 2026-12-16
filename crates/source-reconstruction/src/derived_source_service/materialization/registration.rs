use persistence_sqlite::CaseReadAccess;
use std::path::PathBuf;

use domain::{
    structure::{AcquisitionId, SourceRevisionContent},
    DataSource, DataSourceId, DataSourceKind, DataSourcePlatform, DataSourceProvenance,
    DataSourceProvenanceStatus,
};
use persistence_sqlite::repositories::CephRbdLineageAggregate;
use persistence_sqlite::repositories::CephRbdLineageRecord;
use persistence_sqlite::repositories::CephRbdLineageRepo;
use persistence_sqlite::repositories::CephRbdReplicaRecord;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StorageObjectRecord;
use persistence_sqlite::repositories::StorageObjectRepo;

use ceph_reconstruction::ceph_reconstruction::{
    bind_ceph_object_version_in_tx, rbd_native_object_id, RbdImageDescriptor, RbdReplicaPolicy,
};

use super::{DerivedSourceError, DerivedSourceResult};

pub(in crate::derived_source_service) fn validate_existing_registration(
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    ceph_scope_id: &str,
    existing_source: &DataSource,
    desired_source: &DataSource,
    descriptor: &RbdImageDescriptor,
    replica_records: &[CephRbdReplicaRecord],
    policy: &RbdReplicaPolicy,
) -> DerivedSourceResult<String> {
    if existing_source.kind != DataSourceKind::CephRbd
        || existing_source.source_path != desired_source.source_path
    {
        return Err(DerivedSourceError::InconsistentState(format!(
            "derived source {} registration does not match the requested RBD image",
            existing_source.id.0
        )));
    }
    let expected = lineage_aggregate(
        &existing_source.id,
        ceph_scope_id,
        descriptor,
        replica_records,
        policy,
    );
    let stored = CephRbdLineageRepo::new(case_conn)
        .find_by_data_source(&existing_source.id.0)?
        .ok_or_else(|| {
            DerivedSourceError::InconsistentState(format!(
                "derived source {} is missing its RBD lineage",
                existing_source.id.0
            ))
        })?;
    if stored != expected {
        return Err(DerivedSourceError::InconsistentState(format!(
            "derived source {} RBD lineage changed and cannot reuse the existing registration",
            existing_source.id.0
        )));
    }
    let case_id = DataSourceRepo::new(case_conn).case_id(&existing_source.id)?;
    SourceRevisionRepo::new(case_conn).require_current_inputs(&case_id.0, &existing_source.id.0)?;
    let fingerprint = ceph_reconstruction::ceph_reconstruction::load_lineage_fingerprint(
        case_conn,
        &existing_source.id,
    )
    .map_err(|error| DerivedSourceError::Reconstruction(error.to_string()))?;
    Ok(fingerprint)
}

pub(in crate::derived_source_service) fn build_data_source(
    ceph_scope_id: &str,
    data_source_id: &DataSourceId,
    descriptor: &RbdImageDescriptor,
) -> DataSource {
    DataSource {
        id: data_source_id.clone(),
        name: descriptor.metadata.name.clone(),
        kind: DataSourceKind::CephRbd,
        source_path: PathBuf::from(format!(
            "ceph-rbd://{ceph_scope_id}/{}",
            descriptor.metadata.id
        )),
        imported_at: chrono::Utc::now(),
        provenance: DataSourceProvenance {
            source_hash_sha256: None,
            hash_status: domain::DataSourceHashStatus::Unavailable,
            canonical_source_path: None,
            evidence_size: Some(descriptor.metadata.image_size),
            reader_kind: Some("ceph-rbd".to_string()),
            provenance_status: DataSourceProvenanceStatus::Recorded,
            warnings: Vec::new(),
        },
    }
}

pub(super) fn register_derived_source(
    context: &mut super::RbdMaterializationContext<'_>,
    data_source: &DataSource,
    descriptor: &RbdImageDescriptor,
) -> DerivedSourceResult<String> {
    let case_conn = &mut *context.case_conn;
    let case_id = context.case_id;
    let ceph_scope_id = context.ceph_scope_id;
    let replica_records = context.replica_records;
    let policy = context.policy;
    let publication_guard = context.publication_guard;
    let storage = persistence_source::control::source_storage(
        &data_source.id.0,
        Some(DataSourcePlatform::Linux.as_storage_str()),
        Some("vm_disk".to_string()),
    );
    let lineage = lineage_aggregate(
        &data_source.id,
        ceph_scope_id,
        descriptor,
        replica_records,
        policy,
    );
    let storage_object_id = lineage.lineage.parent_storage_object_id.clone();
    persistence_sqlite::repositories::validate_aggregate(&lineage)?;
    let fingerprint = case_conn.with_immediate_tx(|transaction| {
        if let Some(guard) = publication_guard {
            guard(transaction.read())?;
        }
        DataSourceRepo::new(transaction).insert_with_storage(case_id, data_source, &storage)?;
        StorageObjectRepo::new(transaction).insert_if_absent(&StorageObjectRecord {
            id: storage_object_id,
            case_id: case_id.0.clone(),
            object_kind: "ceph_rbd".to_string(),
            name: descriptor.metadata.name.clone(),
            identity_state: "candidate".to_string(),
            status: "discovered".to_string(),
            provenance_json: serde_json::json!({"cephScopeId": ceph_scope_id}).to_string(),
        })?;
        persistence_sqlite::repositories::insert_aggregate_in_transaction(transaction, &lineage)?;
        let fingerprint = bind_publication_revisions(
            transaction,
            &data_source.id,
            descriptor.metadata.image_size,
            replica_records,
        )?;
        bind_ceph_object_version_in_tx(
            transaction,
            &case_id.0,
            &data_source.id.0,
            rbd_native_object_id(ceph_scope_id, descriptor),
            &descriptor.metadata.name,
            &fingerprint,
            domain::structure::NativeVersion::CephRbd {
                image_id: descriptor.metadata.id.clone(),
                pool_id: descriptor.metadata.data_pool_id,
                snapshot_id: descriptor.context.snapshot_id,
                lineage_sha256: fingerprint.clone(),
            },
        )?;
        if let Some(guard) = publication_guard {
            guard(transaction.read())?;
        }

        Ok::<_, DerivedSourceError>(fingerprint)
    })?;
    Ok(fingerprint)
}

fn bind_publication_revisions(
    conn: &(impl persistence_sqlite::CaseWriteAccess + ?Sized),
    data_source_id: &DataSourceId,
    logical_size: u64,
    replicas: &[CephRbdReplicaRecord],
) -> DerivedSourceResult<String> {
    let case_id = DataSourceRepo::new(conn).case_id(data_source_id)?;
    let revisions = SourceRevisionRepo::new(conn);
    let mut inputs = replicas
        .iter()
        .map(|replica| {
            revisions
                .current(&case_id.0, &replica.source_data_source_id)
                .map(|(reference, _)| reference)
        })
        .collect::<Result<Vec<_>, _>>()?;
    inputs.sort_by(|left, right| left.source_id.cmp(&right.source_id));
    inputs.dedup_by(|left, right| left.source_id == right.source_id);
    revisions.bind_inputs(&case_id.0, &data_source_id.0, &inputs)?;
    let fingerprint =
        ceph_reconstruction::ceph_reconstruction::load_lineage_fingerprint(conn, data_source_id)
            .map_err(|error| DerivedSourceError::Reconstruction(error.to_string()))?;
    let metadata_identity = source_kernel::storage::catalog_fingerprint(&fingerprint);
    let acquisition = AcquisitionId(format!(
        "ceph-rbd:{}",
        inputs
            .iter()
            .map(|input| input.source_id.as_str())
            .collect::<Vec<_>>()
            .join("\u{1f}")
    ));
    revisions.bind(
        &case_id.0,
        &data_source_id.0,
        &SourceRevisionContent::derived(acquisition, logical_size, metadata_identity),
        true,
    )?;
    Ok(fingerprint)
}

pub(super) fn lineage_aggregate(
    data_source_id: &DataSourceId,
    ceph_scope_id: &str,
    descriptor: &RbdImageDescriptor,
    replicas: &[CephRbdReplicaRecord],
    policy: &RbdReplicaPolicy,
) -> CephRbdLineageAggregate {
    let metadata = &descriptor.metadata;
    CephRbdLineageAggregate {
        lineage: CephRbdLineageRecord {
            derived_data_source_id: data_source_id.0.clone(),
            parent_ceph_scope_id: ceph_scope_id.to_string(),
            parent_storage_object_id: rbd_native_object_id(ceph_scope_id, descriptor)
                .storage_object_id(),
            image_name: metadata.name.clone(),
            image_id: metadata.id.clone(),
            object_prefix: metadata.object_prefix.clone(),
            image_size: metadata.image_size,
            object_order: metadata.order,
            features: metadata.features,
            stripe_unit: metadata.stripe_unit,
            stripe_count: metadata.stripe_count,
            data_pool_id: metadata.data_pool_id,
            scope_identity: descriptor.scope_identity.clone(),
            operation_features: descriptor.context.operation_features,
            has_parent: descriptor.context.has_parent,
            snapshot_id: descriptor.context.snapshot_id,
            encrypted: descriptor.context.encrypted,
            expected_replica_count: policy.expected_count() as u32,
            replica_policy_fingerprint: policy.fingerprint(),
        },
        replicas: replicas.to_vec(),
    }
}
