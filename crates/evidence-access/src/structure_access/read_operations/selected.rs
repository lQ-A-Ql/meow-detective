use std::{
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::{
    ByteRange, NativeReadContinuation, NativeReadPlanExpansion, NativeReadPlanRef, ReadOperation,
    ReadOperationPlan, SourceRevisionRef,
};
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use source_kernel::source_runtime::SourceReadScope;

use super::{
    plan_registered_block_mapping, project_mapping, RegisteredBlockMapping, RegisteredMappingError,
    NATIVE_OPERATION_PAGE_BYTES,
};
use crate::source_runtime::collection_input::MappedCollectionInput;
use crate::source_runtime::content::{prepare_registered_content, PreparedContent};

mod native;

pub struct RegisteredReadPlanPage {
    pub plan: ReadOperationPlan,
    pub continuation: Option<NativeReadContinuation>,
}

pub(in crate::structure_access) struct PreparedReadPlan {
    pub plan: Arc<ReadOperationPlan>,
    pub source: SourceRevisionRef,
    scope: SourceReadScope,
    pub(in crate::structure_access) content: Option<PreparedContent>,
    body: PreparedBody,
    _metadata: source_kernel::resources::ResourcePermit,
}

enum PreparedBody {
    Detailed(Arc<RegisteredBlockMapping>),
    Deferred(crate::mdraid::read_plan::MdReadPlanCache),
    Observed,
}

pub struct RegisteredPreparedPlan {
    prepared: PreparedReadPlan,
}

impl RegisteredPreparedPlan {
    pub fn range_domains(
        &self,
        roots: &[domain::structure::StorageRoot],
    ) -> Result<Option<domain::structure::RangeDomains>, domain::structure::OperationModelError>
    {
        let PreparedBody::Detailed(mapping) = &self.prepared.body else {
            return Ok(None);
        };
        let mut widths = std::collections::BTreeMap::new();
        for node in &mapping.nodes {
            let super::NativeBlockMapping::Md(md) = &node.mapping else {
                continue;
            };
            for step in &md.native.steps {
                if let fs_lvm::mdraid::MdReadOperation::Parity { recovery, .. } = &step.operation {
                    widths.insert(
                        (md.view_id.as_str(), step.logical_start, step.length),
                        recovery.parameters.data_disks as usize,
                    );
                }
            }
        }
        self.plan().range_domains(roots, |node| {
            widths
                .get(&(
                    node.view_id.as_str(),
                    node.output_range.start(),
                    node.output_range.length(),
                ))
                .copied()
        })
    }

    pub fn plan(&self) -> &ReadOperationPlan {
        &self.prepared.plan
    }

    pub(in crate::structure_access) fn into_prepared(self) -> PreparedReadPlan {
        self.prepared
    }

    pub(in crate::structure_access) fn prepared(&self) -> &PreparedReadPlan {
        &self.prepared
    }
}

pub(in crate::structure_access) struct PreparedReadPage {
    pub plan: Arc<ReadOperationPlan>,
    pub mapping: Arc<RegisteredBlockMapping>,
    pub expansion: Option<NativeReadPlanExpansion>,
}

pub(in crate::structure_access) fn reference(
    plan: &ReadOperationPlan,
) -> Result<NativeReadPlanRef, RegisteredMappingError> {
    NativeReadPlanRef::from_plan(plan)
        .map_err(|error| RegisteredMappingError::Io(std::io::Error::other(error)))
}

pub(in crate::structure_access) fn prepared(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    scope: SourceReadScope,
    range: ByteRange,
    cancel: &AtomicBool,
) -> Result<RegisteredPreparedPlan, RegisteredMappingError> {
    let source = scope.source().clone();
    Ok(RegisteredPreparedPlan {
        prepared: prepare(connection, root, scope, &source, range, None, cancel)?,
    })
}

pub(in crate::structure_access) fn prepare(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    scope: SourceReadScope,
    source: &SourceRevisionRef,
    range: ByteRange,
    content: Option<PreparedContent>,
    cancel: &AtomicBool,
) -> Result<PreparedReadPlan, RegisteredMappingError> {
    source_kernel::source_runtime::check_active(cancel, None)?;
    let revisions = SourceRevisionRepo::new(connection);
    revisions.require_current(source)?;
    let (_, revision) = revisions.current(&source.case_id, &source.source_id)?;
    range.validate(revision.logical_size)?;
    let kind = DataSourceRepo::new(connection)
        .source_kind(&domain::DataSourceId(source.source_id.clone()))?;
    if kind == domain::DataSourceKind::CephRbd {
        let version =
            source_kernel::source_runtime::object_version_for_revision(connection, source)?
                .ok_or(RegisteredMappingError::MissingVersion)?;
        return observed(connection, scope, source, range, &version.mapping_digest);
    }
    if matches!(
        kind,
        domain::DataSourceKind::MdRaid | domain::DataSourceKind::LvmLogicalVolume
    ) && range.length() > NATIVE_OPERATION_PAGE_BYTES
    {
        let capture =
            domain::structure::SourceCaptureRef::new(source.clone(), revision.acquisition_id)
                .map_err(|_| RegisteredMappingError::Changed)?;
        let input = MappedCollectionInput::registered(connection, root, &capture)
            .map_err(|error| RegisteredMappingError::Io(std::io::Error::other(error)))?;
        return retained(
            scope,
            source,
            Arc::new(native::entry(&input, range)?),
            PreparedBody::Deferred(crate::mdraid::read_plan::MdReadPlanCache::default()),
            None,
        );
    }
    let mapping = Arc::new(plan_registered_block_mapping(
        connection, source, range, cancel,
    )?);
    let content = if matches!(
        kind,
        domain::DataSourceKind::Raw | domain::DataSourceKind::E01
    ) {
        Some(match content {
            Some(content) => content,
            None => prepare_registered_content(connection, root, source)?,
        })
    } else {
        None
    };
    let plan = Arc::new(project_mapping(
        connection,
        root,
        &mapping,
        content.as_ref(),
        cancel,
    )?);
    retained(
        scope,
        source,
        plan,
        PreparedBody::Detailed(mapping),
        content,
    )
}

fn retained(
    scope: SourceReadScope,
    source: &SourceRevisionRef,
    plan: Arc<ReadOperationPlan>,
    body: PreparedBody,
    content: Option<PreparedContent>,
) -> Result<PreparedReadPlan, RegisteredMappingError> {
    let serialized = serde_json::to_vec(plan.as_ref())
        .map_err(std::io::Error::other)?
        .len();
    let native = match &body {
        PreparedBody::Detailed(mapping) => serde_json::to_vec(mapping.as_ref())
            .map_err(std::io::Error::other)?
            .len(),
        PreparedBody::Deferred(_) | PreparedBody::Observed => 0,
    };
    let bytes = serialized
        .checked_add(native)
        .and_then(|bytes| bytes.checked_mul(2))
        .and_then(|bytes| bytes.checked_add(4096))
        .ok_or(RegisteredMappingError::Overflow)? as u64;
    let metadata = source_kernel::resources::current_pool()
        .try_acquire(
            source_kernel::resources::Resources {
                bytes,
                metadata: bytes,
                ..Default::default()
            },
            None,
        )
        .map_err(|error| RegisteredMappingError::Io(error.into_io()))?;
    Ok(PreparedReadPlan {
        scope,
        content,
        source: source.clone(),
        plan,
        body,
        _metadata: metadata,
    })
}

pub(in crate::structure_access) fn observed(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    scope: SourceReadScope,
    source: &SourceRevisionRef,
    range: ByteRange,
    target: &str,
) -> Result<PreparedReadPlan, RegisteredMappingError> {
    let revisions = SourceRevisionRepo::new(connection);
    revisions.require_current(source)?;
    let (_, revision) = revisions.current(&source.case_id, &source.source_id)?;
    let version = source_kernel::source_runtime::object_version_for_revision(connection, source)?
        .ok_or(RegisteredMappingError::MissingVersion)?;
    let capture = domain::structure::SourceCaptureRef::new(source.clone(), revision.acquisition_id)
        .map_err(|_| RegisteredMappingError::Changed)?;
    let plan = source_kernel::source_runtime::native_proof_plan(capture, &version, target, range)?;
    retained(scope, source, Arc::new(plan), PreparedBody::Observed, None)
}

pub(in crate::structure_access) fn accept(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    scope: SourceReadScope,
    source: &SourceRevisionRef,
    selected: &ReadOperationPlan,
    content: Option<PreparedContent>,
    cancel: &AtomicBool,
) -> Result<PreparedReadPlan, RegisteredMappingError> {
    selected.validate()?;
    let node = selected
        .operations
        .iter()
        .find(|node| node.id == selected.root_operation_id)
        .ok_or(RegisteredMappingError::MissingInput)?;
    let actual = prepare(
        connection,
        root,
        scope,
        source,
        node.output_range,
        content,
        cancel,
    )?;
    if actual.plan.as_ref() != selected {
        return Err(RegisteredMappingError::Changed);
    }
    Ok(actual)
}

impl PreparedReadPlan {
    pub(in crate::structure_access) fn page(
        &self,
        connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        root: &Path,
        range: ByteRange,
        cancel: &AtomicBool,
    ) -> Result<PreparedReadPage, RegisteredMappingError> {
        let selected_root = self
            .plan
            .operations
            .iter()
            .find(|node| node.id == self.plan.root_operation_id)
            .ok_or(RegisteredMappingError::MissingInput)?;
        if range.length() > NATIVE_OPERATION_PAGE_BYTES {
            return Err(RegisteredMappingError::limit(
                domain::structure::ResourceKind::Bytes,
                range.length(),
                NATIVE_OPERATION_PAGE_BYTES,
            ));
        }
        if range.start() < selected_root.output_range.start()
            || range.end() > selected_root.output_range.end()
        {
            return Err(RegisteredMappingError::Changed);
        }
        match &self.body {
            PreparedBody::Observed => Err(RegisteredMappingError::Unsupported),
            PreparedBody::Detailed(mapping) => Ok(PreparedReadPage {
                plan: self.plan.clone(),
                mapping: mapping.clone(),
                expansion: None,
            }),
            PreparedBody::Deferred(cache) => {
                let mapping = Arc::new(
                    crate::structure_access::block_mapping::plan_registered_block_mapping_cached(
                        connection,
                        &self.source,
                        range,
                        cancel,
                        cache,
                    )?,
                );
                let page = Arc::new(project_mapping(connection, root, &mapping, None, cancel)?);
                native::validate_page(selected_root, &page)?;
                let selected = reference(&self.plan)?;
                Ok(PreparedReadPage {
                    plan: page,
                    mapping,
                    expansion: Some(NativeReadPlanExpansion {
                        selected: selected.clone(),
                        entry_operation_id: selected_root.id.clone(),
                        output_range: range,
                        continuation: (range.end() < selected_root.output_range.end()).then(|| {
                            NativeReadContinuation {
                                selected,
                                entry_operation_id: selected_root.id.clone(),
                                next_start: range.end(),
                            }
                        }),
                    }),
                })
            }
        }
    }
}

impl PreparedReadPlan {
    pub(in crate::structure_access) fn scope(&self) -> &SourceReadScope {
        &self.scope
    }
}

pub fn expand_registered_read_operations(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    selected: &ReadOperationPlan,
    continuation: &NativeReadContinuation,
    length: u64,
    cancel: &AtomicBool,
) -> Result<RegisteredReadPlanPage, RegisteredMappingError> {
    selected.validate()?;
    let node = selected
        .operations
        .iter()
        .find(|node| node.id == selected.root_operation_id)
        .ok_or(RegisteredMappingError::MissingInput)?;
    let ReadOperation::NativeRange { capture, .. } = &node.operation else {
        return Err(RegisteredMappingError::Unsupported);
    };
    if continuation.selected != reference(selected)?
        || continuation.entry_operation_id != node.id
        || length == 0
    {
        return Err(RegisteredMappingError::Changed);
    }
    if length > NATIVE_OPERATION_PAGE_BYTES {
        return Err(RegisteredMappingError::limit(
            domain::structure::ResourceKind::Bytes,
            length,
            NATIVE_OPERATION_PAGE_BYTES,
        ));
    }
    let scope =
        crate::structure_access::acquire_registered_scope(connection, root, &capture.source)?;
    let prepared = accept(
        connection,
        root,
        scope.clone(),
        &capture.source,
        selected,
        None,
        cancel,
    )?;
    scope.validate_full()?;
    let range = ByteRange::new(continuation.next_start, length)?;
    let page = prepared.page(connection, root, range, cancel)?;
    scope.validate_full()?;
    source_kernel::source_runtime::check_active(cancel, None)?;
    Ok(RegisteredReadPlanPage {
        plan: page.plan.as_ref().clone(),
        continuation: page.expansion.and_then(|expansion| expansion.continuation),
    })
}
