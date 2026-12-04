use std::collections::BTreeSet;

use domain::structure::{
    canonical_identity, canonical_identity_digest, ByteRange, NativeMappingRef, OperationInput,
    ReadOperation,
};
use fs_lvm::read_plan::{NativeLvPathStep, NativeThinReadWitness};
use persistence_sqlite::repositories::storage_object_repo::StorageObjectRepo;

use super::{BlockMappingNode, Projection, RegisteredMappingError};
use crate::structure_access::{LvmMappedSpan, LvmMappedTarget, RegisteredLvmMapping};

pub(super) struct LvLayers<'a> {
    mapping: &'a NativeMappingRef,
    published_view: &'a str,
    root_uuid: Option<&'a str>,
    parents_sha256: String,
}

impl<'a> LvLayers<'a> {
    pub(super) fn new(
        owner: &Projection<'_>,
        node: &'a BlockMappingNode,
        mapping: &'a NativeMappingRef,
        spans: &'a [LvmMappedSpan],
    ) -> Result<Self, RegisteredMappingError> {
        let root_uuid = spans
            .first()
            .and_then(|span| span.lv_path.first())
            .map(|step| step.lv_uuid.as_str());
        if spans
            .iter()
            .any(|span| span.lv_path.first().map(|step| step.lv_uuid.as_str()) != root_uuid)
        {
            return Err(RegisteredMappingError::Changed);
        }
        let version = StorageObjectRepo::new(owner.connection)
            .version_for_source(&node.source.case_id, &node.source.source_id)?
            .ok_or(RegisteredMappingError::MissingVersion)?;
        if version.mapping_sha256 != mapping.mapping_sha256 {
            return Err(RegisteredMappingError::Changed);
        }
        Ok(Self {
            mapping,
            published_view: node.mapping.view_id(),
            root_uuid,
            parents_sha256: canonical_identity_digest(
                "native-lv-layer-parents-v1",
                &(
                    &node.source,
                    &version.parent_source_revisions,
                    &version.acquisition_ids,
                ),
            )?,
        })
    }

    fn step_mapping(
        &self,
        span: &LvmMappedSpan,
        index: usize,
    ) -> Result<NativeMappingRef, RegisteredMappingError> {
        let step = &span.lv_path[index];
        let view_id = if Some(step.lv_uuid.as_str()) == self.root_uuid {
            self.mapping.view_id.clone()
        } else {
            canonical_identity(
                "registered-lv-layer-view-v1",
                &(&step.lv_uuid, self.published_view, &self.parents_sha256),
            )?
        };
        Ok(NativeMappingRef {
            view_id,
            version_witness_sha256: canonical_identity_digest(
                "native-lv-path-step-v1",
                &(self.mapping, span, index),
            )?,
            ..self.mapping.clone()
        })
    }
}

pub(super) fn project(
    owner: &mut Projection<'_>,
    node: &BlockMappingNode,
    mapping: &RegisteredLvmMapping,
) -> Result<String, RegisteredMappingError> {
    let witness = Projection::witness(
        &mapping.view_id,
        "fs-lvm",
        "native-lv-range/1",
        &mapping.mapping_sha256,
        mapping,
    )?;
    let layers = LvLayers::new(owner, node, &witness, &mapping.spans)?;
    if !mapping.spans.is_empty() && layers.root_uuid.is_none() {
        return Err(RegisteredMappingError::Changed);
    }
    let mut inputs = Vec::new();
    for span in &mapping.spans {
        let id = span_operation(owner, node, span, &layers, mapping.thin_witness.as_ref())?;
        inputs.push(OperationInput {
            operation_id: id,
            role: "extent".into(),
            range: span.logical_range,
        });
    }
    let metadata = metadata_inputs(
        owner,
        node,
        &mapping.metadata_spans,
        &layers,
        mapping.thin_witness.as_ref(),
    )?;
    inputs.extend(metadata);
    owner.insert(
        &mapping.view_id,
        mapping.requested,
        ReadOperation::MapExtents {
            mapping: witness,
            inputs,
        },
    )
}

pub(super) fn metadata_inputs(
    owner: &mut Projection<'_>,
    node: &BlockMappingNode,
    spans: &[LvmMappedSpan],
    layers: &LvLayers<'_>,
    thin: Option<&NativeThinReadWitness>,
) -> Result<Vec<OperationInput>, RegisteredMappingError> {
    let mut result = Vec::new();
    let mut seen = BTreeSet::new();
    for span in spans {
        let witness = thin.ok_or(RegisteredMappingError::Changed)?;
        if !matches!(span.target, LvmMappedTarget::PhysicalVolume { .. })
            || span.lv_path.first().map(|step| step.lv_uuid.as_str())
                != Some(witness.metadata_lv_uuid.as_str())
        {
            return Err(RegisteredMappingError::Changed);
        }
        let input = OperationInput {
            operation_id: span_operation(owner, node, span, layers, None)?,
            role: "metadata".into(),
            range: span.logical_range,
        };
        if seen.insert((input.operation_id.clone(), input.range)) {
            result.push(input);
        }
    }
    Ok(result)
}

pub(super) fn span_operation(
    owner: &mut Projection<'_>,
    node: &BlockMappingNode,
    span: &LvmMappedSpan,
    layers: &LvLayers<'_>,
    thin: Option<&NativeThinReadWitness>,
) -> Result<String, RegisteredMappingError> {
    validate_path(span)?;
    match &span.target {
        LvmMappedTarget::PhysicalVolume {
            source,
            source_range,
            ..
        } => {
            let mut input = owner.input(node, &source.source, *source_range, "backing")?;
            if span.lv_path.is_empty() {
                return window(owner, input, span.logical_range, layers.mapping);
            }
            for (index, step) in span.lv_path.iter().enumerate().rev() {
                let range = path_range(step)?;
                let mapping = layers.step_mapping(span, index)?;
                input = OperationInput {
                    operation_id: window(owner, input, range, &mapping)?,
                    role: "extent".into(),
                    range,
                };
            }
            Ok(input.operation_id)
        }
        LvmMappedTarget::NativeZero { reason } => {
            let witness = thin.ok_or(RegisteredMappingError::Changed)?;
            if span.lv_path.len() != 1
                || span.lv_path.first().map(|step| step.lv_uuid.as_str()) != layers.root_uuid
            {
                return Err(RegisteredMappingError::Changed);
            }
            let reason = match reason {
                fs_lvm::read_plan::NativeZeroReason::UnmappedThinBlock => {
                    domain::structure::NativeZeroReason::UnmappedThinBlock
                }
            };
            owner.insert(
                &layers.mapping.view_id,
                span.logical_range,
                ReadOperation::NativeZero {
                    mapping: layers.mapping.clone(),
                    range: span.logical_range,
                    reason,
                    evidence_sha256: canonical_identity_digest(
                        "native-thin-hole-v1",
                        &(witness, span.logical_range),
                    )?,
                },
            )
        }
    }
}

fn path_range(step: &NativeLvPathStep) -> Result<ByteRange, RegisteredMappingError> {
    Ok(ByteRange::new(step.range.start, step.range.length)?)
}

fn validate_path(span: &LvmMappedSpan) -> Result<(), RegisteredMappingError> {
    if span.lv_path.len() > 64 {
        return Err(RegisteredMappingError::limit(
            domain::structure::ResourceKind::DependencyDepth,
            span.lv_path.len() as u64,
            64,
        ));
    }
    let mut layers = BTreeSet::new();
    for (index, step) in span.lv_path.iter().enumerate() {
        let range = path_range(step)?;
        if step.lv_uuid.trim().is_empty()
            || !layers.insert(&step.lv_uuid)
            || range.length() != span.logical_range.length()
            || index == 0 && range != span.logical_range
        {
            return Err(RegisteredMappingError::Changed);
        }
    }
    Ok(())
}

pub(super) fn window(
    owner: &mut Projection<'_>,
    input: OperationInput,
    output: ByteRange,
    mapping: &NativeMappingRef,
) -> Result<String, RegisteredMappingError> {
    owner.insert(
        &mapping.view_id,
        output,
        ReadOperation::Window {
            input,
            output_range: output,
            mapping: Some(mapping.clone()),
        },
    )
}
