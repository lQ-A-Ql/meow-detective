use std::path::Path;

use domain::{structure::SourceRevisionRef, DataSourceId};
use persistence_source::SourceReadRef;
use persistence_sqlite::repositories::CephRbdLineageAggregate;
use persistence_sqlite::CaseReadAccess;
use sha2::{Digest, Sha256};

use super::{
    derived_reader::{build_replica_bindings, descriptor_from_lineage, load_lineage},
    open_rbd_head_image, BluestoreDeviceOpener, DerivedRbdReaderError, RbdImageDescriptor,
    RbdReplicaPolicy, SharedRadosObjectProvider, SourceBoundLvmError, SourceDbRadosObjectProvider,
};

pub trait RevisionGuard: Send + Sync {
    fn source(&self) -> &SourceRevisionRef;
    fn validate(&self) -> std::io::Result<()>;
}

pub trait RbdReadScope: RevisionGuard + Clone {
    fn image_opener(&self) -> Box<dyn super::SourceBoundEvidenceOpener + Send>;
    fn fork(&self) -> std::io::Result<Self>;
    fn dependencies(&self) -> &[SourceRevisionRef];
    fn wrap(
        &self,
        reader: Box<dyn evidence_core::EvidenceReader>,
    ) -> std::io::Result<Box<dyn evidence_core::EvidenceReader>>;
}

#[derive(Clone)]
pub struct DerivedRbdRuntime<S> {
    scope: S,
    data_source_id: DataSourceId,
    lineage_fingerprint: String,
    descriptor: RbdImageDescriptor,
    provider: SharedRadosObjectProvider,
    cache_capacity_bytes: usize,
}

struct PreviewBluestoreDeviceOpener {
    images: Box<dyn super::SourceBoundEvidenceOpener + Send>,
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
                    base: self.images.as_ref(),
                    observations,
                    inventory_id,
                },
            );
        }
        super::source_bound_lvm::open_source_bound_bluestore_lvm_with_opener(
            &source_connection,
            data_source_id,
            inventory_id,
            self.images.as_ref(),
        )
    }
}

impl<S: RbdReadScope> DerivedRbdRuntime<S> {
    pub fn for_worker(&self) -> std::io::Result<Self> {
        Ok(Self {
            scope: self.scope.fork()?,
            ..self.clone()
        })
    }

    pub fn read_scope(&self) -> &S {
        &self.scope
    }

    pub fn validate(&self) -> std::io::Result<()> {
        self.scope.validate()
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

pub fn build_runtime<S: RbdReadScope>(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    scope: S,
    mapping_digest: &str,
    open_parent: impl Fn(
        &DataSourceId,
    ) -> Result<persistence_source::SourceReadSession, DerivedRbdReaderError>,
    observations: Option<evidence_core::reader::NativeReadLog>,
) -> Result<DerivedRbdRuntime<S>, DerivedRbdReaderError> {
    scope
        .validate()
        .map_err(|error| DerivedRbdReaderError::Open(error.to_string()))?;
    let reference = scope.source();
    persistence_sqlite::repositories::SourceRevisionRepo::new(case_conn)
        .require_current(reference)?;
    let derived_data_source_id = DataSourceId(reference.source_id.clone());
    let aggregate = load_lineage(case_conn, &derived_data_source_id)?;
    let fingerprint = lineage_fingerprint(&aggregate);
    if mapping_digest != fingerprint {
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
    if aggregate.lineage.replica_policy_fingerprint != policy_fingerprint {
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
    let replicas = build_replica_bindings(case_conn, case_root, &aggregate, open_parent)?;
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
            images: scope.image_opener(),
            observations: observations.clone(),
        }),
    )
    .map_err(|error| DerivedRbdReaderError::Provider(error.to_string()))?;
    provider.observations = observations;
    let cache_capacity_bytes = provider.cache_capacity_bytes();

    Ok(DerivedRbdRuntime {
        scope,
        data_source_id: derived_data_source_id,
        lineage_fingerprint: fingerprint,
        descriptor,
        provider: SharedRadosObjectProvider::new(provider),
        cache_capacity_bytes,
    })
}

fn load_proven_rbd_policy(
    case_root: &Path,
    ceph_scope_id: &domain::CephScopeId,
) -> Result<RbdReplicaPolicy, DerivedRbdReaderError> {
    let report = crate::cluster_scope::read_ceph_scope_coverage_report(case_root, &ceph_scope_id.0)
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
