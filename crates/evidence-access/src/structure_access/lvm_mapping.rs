use std::{collections::BTreeMap, path::PathBuf, sync::atomic::AtomicBool};

use domain::structure::{ByteRange, SourceRevisionRef};
use fs_lvm::read_plan::{NativeLvPathStep, NativeLvReadTarget};
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StorageObjectRepo;
use serde::Serialize;

use super::{source_binding::bind_version_sources, RegisteredMappingError};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LvmMappedSpan {
    pub logical_range: ByteRange,
    pub lv_path: Vec<NativeLvPathStep>,
    pub target: LvmMappedTarget,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum LvmMappedTarget {
    PhysicalVolume {
        source: super::source_binding::BoundMappingSource,
        pv_uuid: Option<String>,
        source_range: ByteRange,
    },
    NativeZero {
        reason: fs_lvm::read_plan::NativeZeroReason,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisteredLvmMapping {
    pub view_id: String,
    pub source: SourceRevisionRef,
    pub requested: ByteRange,
    pub mapping_digest: String,
    pub spans: Vec<LvmMappedSpan>,
    pub thin_witness: Option<fs_lvm::read_plan::NativeThinReadWitness>,
    pub metadata_spans: Vec<LvmMappedSpan>,
}

pub fn plan_registered_lvm_mapping(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    source: &SourceRevisionRef,
    requested: ByteRange,
    cancel: &AtomicBool,
) -> Result<RegisteredLvmMapping, RegisteredMappingError> {
    SourceRevisionRepo::new(connection).require_current(source)?;
    let id = domain::DataSourceId(source.source_id.clone());
    let sources = DataSourceRepo::new(connection);
    if sources.source_kind(&id)? != domain::DataSourceKind::LvmLogicalVolume {
        return Err(RegisteredMappingError::Unsupported);
    }
    let version = StorageObjectRepo::new(connection)
        .version_for_source(&source.case_id, &source.source_id)?
        .ok_or(RegisteredMappingError::MissingVersion)?;
    let plan = crate::lvm::read_lvm_descriptor(&PathBuf::from(sources.source_path(&id)?))?;
    if crate::lvm::lvm_volume_fingerprint(&plan)? != version.mapping_digest {
        return Err(RegisteredMappingError::Changed);
    }
    let native = crate::lvm::plan_lvm_range(&plan, requested, cancel)?;
    let inputs = plan
        .sources
        .iter()
        .map(|input| (PathBuf::from(&input.source_path), input.source_kind.clone()))
        .collect::<BTreeMap<_, _>>();
    let bound = bind_version_sources(
        connection,
        &version,
        &inputs.into_iter().collect::<Vec<_>>(),
    )?;
    let thin_witness = native.native.thin_witness.clone();
    let metadata_spans = match &thin_witness {
        Some(witness) => bind_lvm_spans(&witness.metadata_spans, &native.sources, &bound)?,
        None => Vec::new(),
    };
    let spans = bind_lvm_spans(&native.native.spans, &native.sources, &bound)?;
    source_kernel::source_runtime::check_active(cancel, None)?;
    SourceRevisionRepo::new(connection).require_current(source)?;
    Ok(RegisteredLvmMapping {
        view_id: super::registered_block_view_id(connection, source)?,
        source: source.clone(),
        requested,
        mapping_digest: version.mapping_digest,
        spans,
        thin_witness,
        metadata_spans,
    })
}

pub(super) fn bind_lvm_spans(
    native_spans: &[fs_lvm::read_plan::NativeLvReadSpan],
    sources: &[crate::lvm::LvmRangeSource],
    bound: &BTreeMap<PathBuf, super::source_binding::BoundMappingSource>,
) -> Result<Vec<LvmMappedSpan>, RegisteredMappingError> {
    let mut spans = Vec::with_capacity(native_spans.len());
    for span in native_spans {
        let target = match &span.target {
            NativeLvReadTarget::PhysicalVolume {
                pv_uuid,
                source_range,
                ..
            } => {
                let matches = sources
                    .iter()
                    .filter(|input| {
                        crate::datasource_service::normalize_lvm_uuid_for_match(&input.pv_uuid)
                            == crate::datasource_service::normalize_lvm_uuid_for_match(pv_uuid)
                    })
                    .collect::<Vec<_>>();
                let [input] = matches.as_slice() else {
                    return Err(RegisteredMappingError::MissingInput);
                };
                let binding = bound
                    .get(&PathBuf::from(&input.source_path).canonicalize()?)
                    .ok_or(RegisteredMappingError::MissingInput)?;
                let range = ByteRange::new(source_range.start, source_range.length)?;
                range.validate(binding.logical_size)?;
                if !input.windows.is_empty()
                    && !input.windows.iter().any(|window| {
                        window.start() <= range.start() && range.end() <= window.end()
                    })
                {
                    return Err(RegisteredMappingError::Changed);
                }
                LvmMappedTarget::PhysicalVolume {
                    source: binding.clone(),
                    pv_uuid: Some(pv_uuid.clone()),
                    source_range: range,
                }
            }
            NativeLvReadTarget::Zero { reason } => LvmMappedTarget::NativeZero { reason: *reason },
        };
        spans.push(LvmMappedSpan {
            logical_range: ByteRange::new(span.logical_range.start, span.logical_range.length)?,
            lv_path: span.lv_path.clone(),
            target,
        });
    }
    Ok(spans)
}
