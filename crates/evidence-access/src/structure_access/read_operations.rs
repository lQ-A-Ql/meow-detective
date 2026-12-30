use persistence_sqlite::CaseReadAccess;
use std::{collections::BTreeMap, path::Path, sync::atomic::AtomicBool};

use crate::source_runtime::content::{prepare_registered_content, PreparedContent};
use domain::structure::{
    canonical_blake3, canonical_identity, AddressSpace, ByteRange, NativeMappingRef,
    OperationInput, ReadOperation, ReadOperationNode, ReadOperationPlan, SourceRevisionRef,
};
use serde::Serialize;

use super::{
    plan_registered_block_mapping, BlockMappingNode, BoundMappingSource, NativeBlockMapping,
    RegisteredBlockMapping, RegisteredMappingError,
};

mod lvm;
mod md;
pub(in crate::structure_access) mod selected;

pub use selected::{
    expand_registered_read_operations, RegisteredPreparedPlan, RegisteredReadPlanPage,
};

pub use domain::structure::NATIVE_READ_PAGE_BYTES as NATIVE_OPERATION_PAGE_BYTES;

pub fn plan_registered_read_operations(
    connection: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    source: &SourceRevisionRef,
    range: ByteRange,
    cancel: &AtomicBool,
) -> Result<ReadOperationPlan, RegisteredMappingError> {
    let scope = super::acquire_registered_scope(connection, case_root, source)?;
    Ok(
        prepare_registered_read_operations(connection, case_root, scope, range, cancel)?
            .plan()
            .clone(),
    )
}

pub fn prepare_registered_read_operations(
    connection: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    scope: source_kernel::source_runtime::SourceReadScope,
    range: ByteRange,
    cancel: &AtomicBool,
) -> Result<RegisteredPreparedPlan, RegisteredMappingError> {
    let prepared = selected::prepared(connection, case_root, scope, range, cancel)?;
    prepared.prepared().scope().validate_full()?;
    source_kernel::source_runtime::check_active(cancel, None)?;
    Ok(prepared)
}

pub(super) fn project_mapping(
    connection: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    mapping: &RegisteredBlockMapping,
    content: Option<&PreparedContent>,
    cancel: &AtomicBool,
) -> Result<ReadOperationPlan, RegisteredMappingError> {
    let root = mapping
        .nodes
        .iter()
        .find(|node| node.id == mapping.root_id)
        .ok_or(RegisteredMappingError::MissingInput)?;
    let mut projection = Projection {
        connection: connection.read(),
        case_root,
        mapping,
        cancel,
        content,
        operations: BTreeMap::new(),
        completed: BTreeMap::new(),
    };
    let root_operation_id = projection.project(root)?;
    let plan = ReadOperationPlan {
        view_id: root.mapping.view_id().into(),
        target_id: domain::structure::TargetSelector::Block {
            view_id: root.mapping.view_id().into(),
            range: root.requested,
        }
        .identity()
        .map_err(|_| RegisteredMappingError::Changed)?,
        root_operation_id,
        operations: projection.operations.into_values().collect(),
    };
    plan.validate()?;
    Ok(plan)
}

struct Projection<'a> {
    connection: persistence_sqlite::CaseReadView<'a>,
    case_root: &'a Path,
    mapping: &'a RegisteredBlockMapping,
    cancel: &'a AtomicBool,
    content: Option<&'a PreparedContent>,
    operations: BTreeMap<String, ReadOperationNode>,
    completed: BTreeMap<String, String>,
}

impl Projection<'_> {
    fn project(&mut self, node: &BlockMappingNode) -> Result<String, RegisteredMappingError> {
        source_kernel::source_runtime::check_active(self.cancel, None)?;
        if let Some(id) = self.completed.get(&node.id) {
            return Ok(id.clone());
        }
        let id = match &node.mapping {
            NativeBlockMapping::Backing { view_id, source } => {
                self.backing(node, view_id, source)?
            }
            NativeBlockMapping::Lvm(mapping) => lvm::project(self, node, mapping)?,
            NativeBlockMapping::Md(mapping) => md::project(self, node, mapping)?,
        };
        self.completed.insert(node.id.clone(), id.clone());
        Ok(id)
    }

    fn insert(
        &mut self,
        view: &str,
        range: ByteRange,
        operation: ReadOperation,
    ) -> Result<String, RegisteredMappingError> {
        operation.validate()?;
        let id = canonical_identity("native-read-operation-v1", &(view, range, &operation))?;
        if self.operations.len() >= 4096 && !self.operations.contains_key(&id) {
            return Err(RegisteredMappingError::limit(
                domain::structure::ResourceKind::ReadOperations,
                self.operations.len() as u64 + 1,
                4096,
            ));
        }
        let output_space = if matches!(operation, ReadOperation::ReadBackingRange { .. }) {
            AddressSpace::PhysicalByte
        } else {
            AddressSpace::LogicalBlock
        };
        self.operations.insert(
            id.clone(),
            ReadOperationNode {
                id: id.clone(),
                view_id: view.into(),
                output_space,
                output_range: range,
                operation,
            },
        );
        Ok(id)
    }

    fn witness<T: Serialize + ?Sized>(
        &self,
        node: &BlockMappingNode,
        view: &str,
        adapter: (&str, &str),
        digest: &str,
        value: &T,
    ) -> Result<NativeMappingRef, RegisteredMappingError> {
        let object = persistence_sqlite::repositories::StorageObjectRepo::new(&self.connection)
            .version_for_source(&node.source.case_id, &node.source.source_id)?
            .ok_or(RegisteredMappingError::MissingVersion)?;
        if object.mapping_digest != digest {
            return Err(RegisteredMappingError::Changed);
        }
        Ok(NativeMappingRef {
            view_id: view.into(),
            adapter_id: adapter.0.into(),
            adapter_version: adapter.1.into(),
            mapping_digest: digest.into(),
            version_witness_blake3: canonical_blake3("native-mapping-witness-v1", value)?,
            object_version: object.id,
            native_versions: object.native_versions,
        })
    }

    fn input(
        &mut self,
        node: &BlockMappingNode,
        source: &SourceRevisionRef,
        range: ByteRange,
        role: &str,
    ) -> Result<OperationInput, RegisteredMappingError> {
        let binding = node
            .dependencies
            .iter()
            .find(|dependency| dependency.source == *source && dependency.source_range == range)
            .ok_or(RegisteredMappingError::MissingInput)?;
        let child = self
            .mapping
            .nodes
            .iter()
            .find(|child| child.id == binding.child_id)
            .ok_or(RegisteredMappingError::MissingInput)?;
        Ok(OperationInput {
            operation_id: self.project(child)?,
            role: role.into(),
            range,
        })
    }

    fn backing(
        &mut self,
        node: &BlockMappingNode,
        view: &str,
        source: &BoundMappingSource,
    ) -> Result<String, RegisteredMappingError> {
        if matches!(
            source.source_kind,
            domain::DataSourceKind::CephRbd | domain::DataSourceKind::NestedRange
        ) {
            let capture = domain::structure::SourceCaptureRef::new(
                source.source.clone(),
                domain::structure::AcquisitionId(source.acquisition_id.clone()),
            )?;
            let disk = crate::source_runtime::collection_input::VirtualDisk::registered(
                &self.connection,
                self.case_root,
                &capture,
            )
            .map_err(std::io::Error::other)?;
            let digest = canonical_blake3("registered-virtual-disk-v1", &disk)?;
            let backing = super::source_binding::backing_version(source, &digest)?;
            return self.insert(
                view,
                node.requested,
                ReadOperation::ReadBackingRange {
                    backing,
                    range: node.requested,
                },
            );
        }
        let loaded;
        let content = match self.content {
            Some(content) => content,
            None => {
                loaded =
                    prepare_registered_content(&self.connection, self.case_root, &source.source)?;
                &loaded
            }
        };
        let binding = &content.binding;
        if binding.logical_size != source.logical_size
            || binding.source != source.source
            || content.logical_size != binding.logical_size
            || binding.metadata_identity != content.metadata_identity()
            || content.source_kind != source.source_kind
        {
            return Err(RegisteredMappingError::Changed);
        }
        let backing = super::source_binding::backing_version(source, &binding.manifest_blake3)?;
        self.insert(
            view,
            node.requested,
            ReadOperation::ReadBackingRange {
                backing,
                range: node.requested,
            },
        )
    }
}
