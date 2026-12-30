use persistence_sqlite::CaseReadAccess;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::AtomicBool,
};

use domain::{
    structure::{canonical_identity, ByteRange, ResourceKind, SourceRevisionRef},
    DataSourceId, DataSourceKind,
};
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use serde::Serialize;

use super::{
    plan_registered_lvm_mapping, BoundMappingSource, LvmMappedSpan, LvmMappedTarget,
    RegisteredLvmMapping, RegisteredMappingError, RegisteredMdMapping,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NativeBlockMapping {
    Backing {
        view_id: String,
        source: BoundMappingSource,
    },
    Lvm(RegisteredLvmMapping),
    Md(RegisteredMdMapping),
}

impl NativeBlockMapping {
    pub fn view_id(&self) -> &str {
        match self {
            Self::Backing { view_id, .. } => view_id,
            Self::Lvm(value) => &value.view_id,
            Self::Md(value) => &value.view_id,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockMappingDependency {
    pub child_id: String,
    pub source: SourceRevisionRef,
    pub source_range: ByteRange,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockMappingNode {
    pub id: String,
    pub source: SourceRevisionRef,
    pub requested: ByteRange,
    pub mapping: NativeBlockMapping,
    pub dependencies: Vec<BlockMappingDependency>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisteredBlockMapping {
    pub root_id: String,
    pub nodes: Vec<BlockMappingNode>,
}

pub fn plan_registered_block_mapping(
    connection: &(impl CaseReadAccess + ?Sized),
    source: &SourceRevisionRef,
    requested: ByteRange,
    cancel: &AtomicBool,
) -> Result<RegisteredBlockMapping, RegisteredMappingError> {
    plan_registered_block_mapping_cached(
        connection,
        source,
        requested,
        cancel,
        &crate::mdraid::read_plan::MdReadPlanCache::default(),
    )
}

pub(super) fn plan_registered_block_mapping_cached(
    connection: &(impl CaseReadAccess + ?Sized),
    source: &SourceRevisionRef,
    requested: ByteRange,
    cancel: &AtomicBool,
    cache: &crate::mdraid::read_plan::MdReadPlanCache,
) -> Result<RegisteredBlockMapping, RegisteredMappingError> {
    let mut builder = Builder {
        connection: connection.read(),
        cancel,
        nodes: BTreeMap::new(),
        active: BTreeSet::new(),
        used_units: 0,
        cache,
    };
    let root_id = builder.expand(source, requested)?;
    Ok(RegisteredBlockMapping {
        root_id,
        nodes: builder.nodes.into_values().collect(),
    })
}

struct Builder<'a> {
    connection: persistence_sqlite::CaseReadView<'a>,
    cancel: &'a AtomicBool,
    nodes: BTreeMap<String, BlockMappingNode>,
    active: BTreeSet<(String, String, u64)>,
    used_units: usize,
    cache: &'a crate::mdraid::read_plan::MdReadPlanCache,
}

impl Builder<'_> {
    fn expand(
        &mut self,
        source: &SourceRevisionRef,
        requested: ByteRange,
    ) -> Result<String, RegisteredMappingError> {
        source_kernel::source_runtime::check_active(self.cancel, None)?;
        SourceRevisionRepo::new(&self.connection).require_current(source)?;
        let id = canonical_identity("registered-block-range-v1", &(source, requested))?;
        if self.nodes.contains_key(&id) {
            return Ok(id);
        }
        let key = (
            source.case_id.clone(),
            source.source_id.clone(),
            source.revision,
        );
        if self.active.len() >= 64 {
            return Err(RegisteredMappingError::limit(
                ResourceKind::DependencyDepth,
                self.active.len() as u64 + 1,
                64,
            ));
        }
        if self.nodes.len() + self.active.len() >= 4096 {
            return Err(RegisteredMappingError::limit(
                ResourceKind::MappingNodes,
                (self.nodes.len() + self.active.len()) as u64 + 1,
                4096,
            ));
        }
        if !self.active.insert(key.clone()) {
            return Err(RegisteredMappingError::Cycle);
        }
        let mapping = self.native(source, requested)?;
        let units = match &mapping {
            NativeBlockMapping::Backing { .. } => 1,
            NativeBlockMapping::Lvm(mapping) => {
                mapping.spans.len() + mapping.metadata_spans.len() + 1
            }
            NativeBlockMapping::Md(mapping) => {
                mapping.native.steps.len()
                    + mapping
                        .members
                        .iter()
                        .map(|member| member.spans.len() + member.metadata_spans.len() + 1)
                        .sum::<usize>()
                    + 1
            }
        };
        self.used_units = self
            .used_units
            .checked_add(units)
            .ok_or(RegisteredMappingError::Overflow)?;
        if self.used_units > 16384 {
            return Err(RegisteredMappingError::limit(
                ResourceKind::ReadOperations,
                self.used_units as u64,
                16384,
            ));
        }
        let inputs = dependencies(&mapping);
        let mut references = Vec::with_capacity(inputs.len());
        for (input, range) in inputs {
            let child_id = self.expand(&input, range)?;
            references.push(BlockMappingDependency {
                child_id,
                source: input,
                source_range: range,
            });
        }
        SourceRevisionRepo::new(&self.connection).require_current(source)?;
        self.nodes.insert(
            id.clone(),
            BlockMappingNode {
                id: id.clone(),
                source: source.clone(),
                requested,
                mapping,
                dependencies: references,
            },
        );
        self.active.remove(&key);
        Ok(id)
    }

    fn native(
        &self,
        source: &SourceRevisionRef,
        requested: ByteRange,
    ) -> Result<NativeBlockMapping, RegisteredMappingError> {
        let sources = DataSourceRepo::new(&self.connection);
        let id = DataSourceId(source.source_id.clone());
        if sources.case_id(&id)?.0 != source.case_id {
            return Err(RegisteredMappingError::MissingInput);
        }
        match sources.source_kind(&id)? {
            DataSourceKind::MdRaid => Ok(NativeBlockMapping::Md(
                super::md_mapping::plan_registered_md_mapping_cached(
                    &self.connection,
                    source,
                    requested,
                    self.cancel,
                    self.cache,
                )?,
            )),
            DataSourceKind::LvmLogicalVolume => Ok(NativeBlockMapping::Lvm(
                plan_registered_lvm_mapping(&self.connection, source, requested, self.cancel)?,
            )),
            kind @ (DataSourceKind::Raw
            | DataSourceKind::E01
            | DataSourceKind::CephRbd
            | DataSourceKind::NestedRange) => {
                let (_, content) = SourceRevisionRepo::new(&self.connection)
                    .current(&source.case_id, &source.source_id)?;
                requested.validate(content.logical_size)?;
                Ok(NativeBlockMapping::Backing {
                    view_id: super::registered_block_view_id(&self.connection, source)?,
                    source: BoundMappingSource {
                        source: source.clone(),
                        source_kind: kind,
                        logical_size: content.logical_size,
                        acquisition_id: content.acquisition_id.0,
                        content_sha256: content.logical_sha256,
                    },
                })
            }
            _ => Err(RegisteredMappingError::Unsupported),
        }
    }
}

fn dependencies(mapping: &NativeBlockMapping) -> Vec<(SourceRevisionRef, ByteRange)> {
    let spans: Vec<&LvmMappedSpan> = match mapping {
        NativeBlockMapping::Backing { .. } => vec![],
        NativeBlockMapping::Lvm(mapping) => mapping
            .spans
            .iter()
            .chain(&mapping.metadata_spans)
            .collect(),
        NativeBlockMapping::Md(mapping) => mapping
            .members
            .iter()
            .flat_map(|member| member.spans.iter().chain(&member.metadata_spans))
            .collect(),
    };
    let mut unique = BTreeMap::new();
    for span in spans {
        if let LvmMappedTarget::PhysicalVolume {
            source,
            source_range,
            ..
        } = &span.target
        {
            unique.insert(
                (
                    source.source.case_id.clone(),
                    source.source.source_id.clone(),
                    source.source.revision,
                    *source_range,
                ),
                (source.source.clone(), *source_range),
            );
        }
    }
    unique.into_values().collect()
}
