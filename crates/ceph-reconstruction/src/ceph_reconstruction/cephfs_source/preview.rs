use std::path::Path;

use ceph_wire::CephFsFileLayout;
use domain::cephfs::CephFsSourceCapability;
use domain::{CaseId, DataSourceId};

use super::{
    lineage::load_runtime,
    materialization::{read_capability_record, validate_assembly_record},
    CephFsSourceError, CephFsSourceResult,
};
use crate::ceph_reconstruction::{
    CephFsDataRangeReader, CephFsFileDataContent, CephFsFileDataDescriptor,
    CephFsSparseExtentProof, RevisionGuard, SourceDbCephFsObjectReader,
};

pub struct CephFsFileReadRequest {
    pub data_source_id: DataSourceId,
    pub size: u64,
    pub filesystem_identity: String,
    pub filesystem_id: i64,
    pub fsmap_epoch: u32,
    pub inode: u64,
    pub stripe_unit: u32,
    pub stripe_count: u32,
    pub object_size: u32,
    pub pool_id: i64,
    pub pool_namespace: String,
    pub inline_data: Option<Vec<u8>>,
    pub sparse_extents: Vec<CephFsSparseExtentProof>,
    pub projection_sha256: String,
}

impl CephFsFileReadRequest {
    fn data_descriptor(&self, pool_id: i64) -> CephFsSourceResult<CephFsFileDataDescriptor> {
        let layout = CephFsFileLayout::new(
            self.stripe_unit,
            self.stripe_count,
            self.object_size,
            pool_id,
            self.pool_namespace.clone(),
        )
        .map_err(|error| CephFsSourceError::InconsistentState(error.to_string()))?;
        CephFsFileDataDescriptor::with_content(
            self.filesystem_identity.clone(),
            self.filesystem_id,
            self.fsmap_epoch,
            self.inode,
            self.size,
            layout,
            CephFsFileDataContent {
                inline_data: self.inline_data.clone(),
                sparse_extents: self.sparse_extents.clone(),
            },
        )
        .map_err(|error| CephFsSourceError::InconsistentState(error.to_string()))
    }
}

pub struct PreparedCephFsFileReader {
    reader: CephFsDataRangeReader<SourceDbCephFsObjectReader>,
    size: u64,
    projection_sha256: String,
    lineage_fingerprint: String,
    scope: Box<dyn RevisionGuard>,
}

impl PreparedCephFsFileReader {
    pub fn validate_scope(&self) -> CephFsSourceResult<()> {
        Ok(self.scope.validate()?)
    }
    pub fn read_range(&mut self, offset: u64, length: usize) -> CephFsSourceResult<Vec<u8>> {
        self.validate_scope()?;
        if offset > self.size {
            return Err(CephFsSourceError::InvalidInput(
                "preview offset exceeds file size",
            ));
        }
        let length =
            length.min(usize::try_from(self.size.saturating_sub(offset)).unwrap_or(usize::MAX));
        let mut bytes = self
            .reader
            .read_range(offset, length)
            .map(|range| range.bytes)
            .map_err(|error| CephFsSourceError::InconsistentState(error.to_string()))?;
        if let Err(error) = self.validate_scope() {
            bytes.fill(0);
            return Err(error);
        }
        Ok(bytes)
    }

    pub fn projection_sha256(&self) -> &str {
        &self.projection_sha256
    }

    pub fn lineage_fingerprint(&self) -> &str {
        &self.lineage_fingerprint
    }
}

pub fn open_cephfs_file_reader(
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    request: &CephFsFileReadRequest,
    scope: impl RevisionGuard + 'static,
) -> CephFsSourceResult<PreparedCephFsFileReader> {
    if request.data_source_id != *data_source_id
        || scope.source().source_id != data_source_id.0
        || scope.source().case_id != case_id.0
    {
        return Err(CephFsSourceError::InvalidInput(
            "file-read request is not bound to this CephFS source",
        ));
    }
    scope.validate()?;
    let runtime = load_runtime(
        case_conn,
        case_root,
        case_id,
        data_source_id,
        request.pool_id,
    )?;
    if runtime.descriptor.identity != request.filesystem_identity
        || runtime.descriptor.filesystem_id != request.filesystem_id
        || runtime.descriptor.fsmap_epoch != request.fsmap_epoch
    {
        return Err(CephFsSourceError::InconsistentState(
            "CephFS preview descriptor does not match lineage".to_string(),
        ));
    }
    let aggregate = persistence_sqlite::repositories::CephFsDerivedLineageRepo::new(case_conn)
        .find_by_data_source(&data_source_id.0)?
        .ok_or_else(|| {
            CephFsSourceError::InconsistentState("CephFS lineage is missing".to_string())
        })?;
    if aggregate.lineage.namespace_projection_sha256 != request.projection_sha256 {
        return Err(CephFsSourceError::InconsistentState(
            "CephFS namespace projection is stale".to_string(),
        ));
    }
    let validation_connection = persistence_source::SourceReadSession::open_registered(
        case_conn,
        case_root,
        data_source_id,
    )?;
    validate_assembly_record(
        &validation_connection,
        &aggregate.lineage,
        &data_source_id.0,
        true,
    )?;
    let capability = read_capability_record(
        &validation_connection,
        &aggregate.lineage,
        &data_source_id.0,
    )?;
    if capability != CephFsSourceCapability::BoundedPreview {
        return Err(CephFsSourceError::CapabilityInsufficient {
            required: "bounded-preview",
            actual: capability.as_str().to_string(),
        });
    }
    let data_descriptor = request.data_descriptor(runtime.resolved_pool_id)?;
    let object_reader = SourceDbCephFsObjectReader::for_data_pool(
        runtime.descriptor,
        runtime.sources,
        runtime.expected_replica_count,
        runtime.resolved_pool_id,
    )
    .map_err(|error| CephFsSourceError::InconsistentState(error.to_string()))?;
    let reader = CephFsDataRangeReader::new(data_descriptor, object_reader)
        .map_err(|error| CephFsSourceError::InconsistentState(error.to_string()))?;
    Ok(PreparedCephFsFileReader {
        reader,
        size: request.size,
        projection_sha256: request.projection_sha256.clone(),
        lineage_fingerprint: runtime.lineage_fingerprint,
        scope: Box::new(scope),
    })
}
