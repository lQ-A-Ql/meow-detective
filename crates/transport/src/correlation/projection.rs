use domain::analysis_query as model;

use crate::{
    proto::meow::{analysis::v1 as governance, correlation::v1 as wire},
    CommandError,
};

fn confidence(value: model::CorrelationConfidence) -> i32 {
    (match value {
        model::CorrelationConfidence::Direct => wire::Confidence::Direct,
        model::CorrelationConfidence::Strong => wire::Confidence::Strong,
        model::CorrelationConfidence::Weak => wire::Confidence::Weak,
        model::CorrelationConfidence::Heuristic => wire::Confidence::Heuristic,
    }) as i32
}

fn jump(value: model::CorrelationJumpTarget) -> Result<wire::JumpTarget, CommandError> {
    let reference = value.evidence_ref.ok_or_else(|| {
        CommandError::internal("correlation jump requires its verified evidence reference")
    })?;
    Ok(wire::JumpTarget {
        route: value.route,
        target_id: value.target_id,
        label: value.label,
        evidence_ref: Some(
            crate::evidence_reference::to_proto(&reference)
                .map_err(CommandError::from_typed_service_error)?,
        ),
    })
}

fn provenance(value: model::CorrelationProvenance) -> wire::Provenance {
    wire::Provenance {
        source_kind: value.source_kind,
        source_record_id: value.source_record_id,
        source_label: value.source_label,
        producer: value.producer,
        producer_version: value.producer_version,
        guarantee_level: match value.guarantee_level {
            model::VerificationGuaranteeLevelDto::Guaranteed => {
                governance::GuaranteeLevel::Guaranteed
            }
            model::VerificationGuaranteeLevelDto::BestEffort => {
                governance::GuaranteeLevel::BestEffort
            }
            model::VerificationGuaranteeLevelDto::Experimental => {
                governance::GuaranteeLevel::Experimental
            }
            model::VerificationGuaranteeLevelDto::NotGuaranteed => {
                governance::GuaranteeLevel::NotGuaranteed
            }
        } as i32,
        warning_summary: value.warning_summary,
    }
}

pub(super) fn node(value: model::CorrelationNode) -> Result<wire::Node, CommandError> {
    Ok(wire::Node {
        id: value.id,
        kind: match value.kind {
            model::CorrelationNodeKind::File => wire::NodeKind::File,
            model::CorrelationNodeKind::Artifact => wire::NodeKind::Artifact,
            model::CorrelationNodeKind::TimelineEvent => wire::NodeKind::TimelineEvent,
        } as i32,
        title: value.title,
        subtitle: value.subtitle,
        source_object_id: value.source_object_id,
        related_count: value.related_count,
        badges: value.badges,
        jumps: value
            .jumps
            .into_iter()
            .map(jump)
            .collect::<Result<_, _>>()?,
    })
}

pub(super) fn edge(value: model::CorrelationEdge) -> wire::Edge {
    wire::Edge {
        id: value.id,
        kind: match value.kind {
            model::CorrelationEdgeKind::SourceReference => wire::EdgeKind::SourceReference,
            model::CorrelationEdgeKind::SharedSourceObject => wire::EdgeKind::SharedSourceObject,
            model::CorrelationEdgeKind::TemporalContext => wire::EdgeKind::TemporalContext,
            model::CorrelationEdgeKind::PathMatch => wire::EdgeKind::PathMatch,
            model::CorrelationEdgeKind::NameMatch => wire::EdgeKind::NameMatch,
            model::CorrelationEdgeKind::RecoveredOriginalPath => {
                wire::EdgeKind::RecoveredOriginalPath
            }
        } as i32,
        from_node_id: value.from_node_id,
        to_node_id: value.to_node_id,
        summary: value.summary,
        confidence: confidence(value.confidence),
    }
}

pub(super) fn cluster(value: model::CorrelationCluster) -> wire::Cluster {
    wire::Cluster {
        id: value.id,
        title: value.title,
        summary: value.summary,
        confidence: confidence(value.confidence),
        families: value.families,
        primary_file_id: value.primary_file_id,
        artifact_count: value.artifact_count,
        timeline_count: value.timeline_count,
        node_ids: value.node_ids,
        edge_ids: value.edge_ids,
        provenance: value.provenance.into_iter().map(provenance).collect(),
    }
}

pub(super) fn lead(value: model::CorrelationLead) -> Result<wire::Lead, CommandError> {
    Ok(wire::Lead {
        id: value.id,
        title: value.title,
        summary: value.summary,
        confidence: confidence(value.confidence),
        families: value.families,
        primary_file_id: value.primary_file_id,
        supporting_node_ids: value.supporting_node_ids,
        match_signals: value.match_signals,
        jumps: value
            .jumps
            .into_iter()
            .map(jump)
            .collect::<Result<_, _>>()?,
        provenance: value.provenance.into_iter().map(provenance).collect(),
        caveats: value.caveats,
    })
}
