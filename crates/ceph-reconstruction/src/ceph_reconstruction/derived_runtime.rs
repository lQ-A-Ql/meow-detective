use std::path::Path;

use domain::{CaseId, DataSourceId};
use persistence_source::SourceReadRef;
use persistence_sqlite::{
    repositories::ceph_rbd_lineage_repo::CephRbdLineageAggregate, CaseReadAccess,
};
use sha2::{Digest, Sha256};

use super::{
    derived_reader::{build_replica_bindings, descriptor_from_lineage, load_lineage},
    open_rbd_head_image, BluestoreDeviceOpener, DerivedRbdReaderError, RbdImageDescriptor,
    RbdReplicaPolicy, SharedRadosObjectProvider, SourceBoundLvmError, SourceDbRadosObjectProvider,
};

#[derive(Clone)]
pub struct DerivedRbdRuntime {
    data_source_id: DataSourceId,
    lineage_fingerprint: String,
    descriptor: RbdImageDescriptor,
    provider: SharedRadosObjectProvider,
    cache_capacity_bytes: usize,
    scope: source_kernel::source_runtime::read_scope::SourceReadScope,
}

struct PreviewBluestoreDeviceOpener {
    case_id: String,
    observations: Option<super::native_observations::CephReadObservations>,
}

impl BluestoreDeviceOpener for PreviewBluestoreDeviceOpener {
    fn open(
        &self,
        source_connection: SourceReadRef<'_>,
        data_source_id: &DataSourceId,
        inventory_id: &str,
    ) -> Result<Box<dyn evidence_core::EvidenceReader>, SourceBoundLvmError> {
        if let Some(observations) = &self.observations {
            return super::source_bound_lvm::open_source_bound_bluestore_lvm_with_opener(
                &source_connection,
                data_source_id,
                inventory_id,
                &super::native_observations::ObservedEvidenceOpener {
                    base: super::source_bound_lvm::CaseScopedFilesystemEvidenceOpener {
                        case_id: &self.case_id,
                    },
                    observations,
                    inventory_id,
                },
            );
        }
        super::source_bound_lvm::open_source_bound_bluestore_lvm_for_case(
            &source_connection,
            data_source_id,
            inventory_id,
            &self.case_id,
        )
    }
}

impl DerivedRbdRuntime {
    pub fn for_worker(&self) -> std::io::Result<Self> {
        Ok(Self {
            scope: self.scope.fork()?,
            ..self.clone()
        })
    }

    pub fn read_scope(&self) -> &source_kernel::source_runtime::read_scope::SourceReadScope {
        &self.scope
    }

    pub fn validate(&self) -> std::io::Result<()> {
        self.scope.validate_cached()
    }
    pub fn data_source_id(&self) -> &DataSourceId {
        &self.data_source_id
    }

    pub fn lineage_fingerprint(&self) -> &str {
        &self.lineage_fingerprint
    }

    pub fn descriptor(&self) -> &RbdImageDescriptor {
        &self.descriptor
    }

    pub fn cache_capacity_bytes(&self) -> usize {
        self.cache_capacity_bytes
    }

    pub fn read_metrics(&self) -> super::RadosProviderReadMetrics {
        self.provider.read_metrics()
    }

    pub fn open_reader(
        &self,
    ) -> Result<Box<dyn evidence_core::EvidenceReader>, DerivedRbdReaderError> {
        let reader = open_rbd_head_image(&self.descriptor, Box::new(self.provider.clone()))
            .map_err(|error| DerivedRbdReaderError::Open(error.to_string()))?;
        self.scope
            .wrap(Box::new(reader))
            .map_err(|error| DerivedRbdReaderError::Open(error.to_string()))
    }
}

pub fn build_derived_rbd_runtime(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    derived_data_source_id: &DataSourceId,
) -> Result<DerivedRbdRuntime, DerivedRbdReaderError> {
    let scope = acquire_scope(case_conn, case_root, case_id, derived_data_source_id)?;
    build_derived_rbd_runtime_bound(case_conn, case_root, scope)
}

pub fn build_derived_rbd_runtime_bound(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    scope: source_kernel::source_runtime::read_scope::SourceReadScope,
) -> Result<DerivedRbdRuntime, DerivedRbdReaderError> {
    build_runtime(case_conn, case_root, scope, None)
}

pub fn open_observed_derived_rbd_reader(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    derived_data_source_id: &DataSourceId,
    observations: evidence_core::reader::NativeReadLog,
) -> Result<Box<dyn evidence_core::EvidenceReader>, DerivedRbdReaderError> {
    let scope = acquire_scope(case_conn, case_root, case_id, derived_data_source_id)?;
    build_runtime(case_conn, case_root, scope, Some(observations))?.open_reader()
}

fn acquire_scope(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    derived_data_source_id: &DataSourceId,
) -> Result<source_kernel::source_runtime::read_scope::SourceReadScope, DerivedRbdReaderError> {
    let (reference, _) =
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(case_conn)
            .current(&case_id.0, &derived_data_source_id.0)?;
    source_kernel::source_runtime::read_scope::SourceReadScope::acquire(case_root, &reference)
        .map_err(|error| DerivedRbdReaderError::Open(error.to_string()))
}

fn build_runtime(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    scope: source_kernel::source_runtime::read_scope::SourceReadScope,
    observations: Option<evidence_core::reader::NativeReadLog>,
) -> Result<DerivedRbdRuntime, DerivedRbdReaderError> {
    scope
        .validate_cached()
        .map_err(|error| DerivedRbdReaderError::Open(error.to_string()))?;
    let reference = scope.source();
    persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(case_conn)
        .require_current(reference)?;
    let case_id = CaseId(reference.case_id.clone());
    let derived_data_source_id = DataSourceId(reference.source_id.clone());
    let aggregate = load_lineage(case_conn, &derived_data_source_id)?;
    let version =
        source_kernel::source_runtime::object_version::for_revision(case_conn, reference)?
            .ok_or_else(|| {
                DerivedRbdReaderError::Provider("RBD public object version is missing".into())
            })?;
    if version.mapping_sha256 != lineage_fingerprint(&aggregate) {
        return Err(DerivedRbdReaderError::Provider(
            "RBD public object version differs from lineage".into(),
        ));
    }
    let policy = load_proven_rbd_policy(
        case_root,
        &domain::CephScopeId(aggregate.lineage.parent_ceph_scope_id.clone()),
    )?;
    let expected_replica_count = policy.expected_count();
    let policy_fingerprint = policy.fingerprint();
    if aggregate.lineage.replica_policy_fingerprint.is_empty()
        || aggregate.lineage.replica_policy_fingerprint != policy_fingerprint
    {
        return Err(DerivedRbdReaderError::Provider(
            "RBD lineage replica policy provenance is missing or stale".to_string(),
        ));
    }
    if aggregate.lineage.expected_replica_count as usize != expected_replica_count
        || aggregate.replicas.len() != expected_replica_count
    {
        return Err(DerivedRbdReaderError::Provider(format!(
            "RBD lineage replica policy requires {expected_replica_count} replicas"
        )));
    }
    let replicas = build_replica_bindings(case_conn, case_root, &case_id, &aggregate)?;
    let descriptor = descriptor_from_lineage(&aggregate);
    let observations = observations
        .map(|log| {
            super::native_observations::CephReadObservations::new(
                case_conn,
                scope.dependencies(),
                log,
                policy_fingerprint,
                descriptor.metadata.data_pool_id,
            )
        })
        .transpose()?;
    let mut provider = SourceDbRadosObjectProvider::with_device_opener_with_policy(
        replicas,
        descriptor.metadata.data_pool_id,
        Vec::new(),
        policy,
        Box::new(PreviewBluestoreDeviceOpener {
            case_id: case_id.0.clone(),
            observations: observations.clone(),
        }),
    )
    .map_err(|error| DerivedRbdReaderError::Provider(error.to_string()))?;
    provider.observations = observations;
    let cache_capacity_bytes = provider.cache_capacity_bytes();

    Ok(DerivedRbdRuntime {
        data_source_id: derived_data_source_id.clone(),
        lineage_fingerprint: lineage_fingerprint(&aggregate),
        descriptor,
        provider: SharedRadosObjectProvider::new(provider),
        cache_capacity_bytes,
        scope,
    })
}

fn load_proven_rbd_policy(
    case_root: &Path,
    ceph_scope_id: &domain::CephScopeId,
) -> Result<RbdReplicaPolicy, DerivedRbdReaderError> {
    let report = crate::cluster_scope::ceph_scope_report::read_ceph_scope_coverage_report(
        case_root,
        &ceph_scope_id.0,
    )
    .map_err(|error| DerivedRbdReaderError::Provider(error.to_string()))?
    .ok_or_else(|| DerivedRbdReaderError::CoverageNotProven {
        state: "missing".to_string(),
    })?;
    if !report.is_complete() {
        return Err(DerivedRbdReaderError::CoverageNotProven {
            state: report.state.as_str().to_string(),
        });
    }
    Ok(report.policy)
}

pub fn load_lineage_fingerprint(
    case_conn: &(impl CaseReadAccess + ?Sized),
    derived_data_source_id: &DataSourceId,
) -> Result<String, DerivedRbdReaderError> {
    load_lineage(case_conn, derived_data_source_id).map(|aggregate| lineage_fingerprint(&aggregate))
}

fn lineage_fingerprint(aggregate: &CephRbdLineageAggregate) -> String {
    let lineage = &aggregate.lineage;
    let mut hasher = Sha256::new();
    for value in [
        lineage.derived_data_source_id.as_str(),
        lineage.parent_ceph_scope_id.as_str(),
        lineage.image_name.as_str(),
        lineage.image_id.as_str(),
        lineage.object_prefix.as_str(),
        lineage.scope_identity.as_str(),
    ] {
        update_fingerprint_field(&mut hasher, value.as_bytes());
    }
    for value in [
        lineage.image_size,
        u64::from(lineage.object_order),
        lineage.features,
        lineage.stripe_unit,
        lineage.stripe_count,
        lineage.data_pool_id as u64,
        lineage.operation_features,
        lineage.snapshot_id.unwrap_or(u64::MAX),
        u64::from(lineage.expected_replica_count),
    ] {
        update_fingerprint_field(&mut hasher, &value.to_le_bytes());
    }
    update_fingerprint_field(&mut hasher, &[u8::from(lineage.has_parent)]);
    update_fingerprint_field(&mut hasher, &[u8::from(lineage.encrypted)]);
    update_fingerprint_field(&mut hasher, lineage.replica_policy_fingerprint.as_bytes());

    for replica in &aggregate.replicas {
        update_fingerprint_field(&mut hasher, &replica.ordinal.to_le_bytes());
        update_fingerprint_field(&mut hasher, replica.source_data_source_id.as_bytes());
        update_fingerprint_field(&mut hasher, replica.inventory_id.as_bytes());
        update_fingerprint_field(&mut hasher, &replica.osd_id.to_le_bytes());
    }
    hex::encode(hasher.finalize())
}

fn update_fingerprint_field(hasher: &mut Sha256, value: &[u8]) {
    hasher.update((value.len() as u64).to_le_bytes());
    hasher.update(value);
}

#[cfg(test)]
#[path = "../../tests/unit/ceph_reconstruction/derived_runtime.rs"]
mod tests;
