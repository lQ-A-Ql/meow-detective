use domain::{
    evidence_lineage::{SupportGroup, SupportSemantics},
    structure::{
        ByteRange, NativeAlgorithmRef, NativeReadSelectionBranch, NativeReadTraceSuccess,
        OperationInput, ReadOperation, VerificationReceipt,
    },
};

use super::super::super::{LineagePublicationError, LineagePublicationResult};
use super::super::spool::Event;
use super::members::{self, Child};
use crate::structure_runtime::native_read_trace::NativeTraceOutcome;

pub(super) fn for_operation(
    receipt: &VerificationReceipt,
    event: &Event,
    operation: &ReadOperation,
    children: &[Child],
) -> LineagePublicationResult<Option<Vec<SupportGroup>>> {
    let NativeTraceOutcome::Succeeded { result } = &event.record.outcome else {
        return Err(LineagePublicationError::Binding);
    };
    let semantics = match operation {
        ReadOperation::NativeReplicaComparison { copies, .. } => {
            let Some(selection) = &result.selection else {
                return Ok(None);
            };
            if selection.branch != NativeReadSelectionBranch::ReplicaComparison
                || children
                    .iter()
                    .any(|child| child.sha256 != result.output_sha256)
            {
                return Err(LineagePublicationError::Binding);
            }
            require_inputs(event, children, copies)?;
            let selected = children.last().ok_or(LineagePublicationError::Binding)?;
            SupportSemantics::SelectedReplica {
                selected: selected.member.evidence().clone(),
                selection_witness_sha256: receipt
                    .native_trace
                    .as_ref()
                    .ok_or(LineagePublicationError::Binding)?
                    .manifest_sha256
                    .clone(),
            }
        }
        ReadOperation::NativeRecovery {
            mapping,
            direct,
            helpers,
            algorithm,
            ..
        } => {
            let Some(selection) = &result.selection else {
                return Ok(None);
            };
            recovery(
                event,
                children,
                direct.as_ref(),
                helpers,
                algorithm,
                selection.branch,
                mapping.object_version.clone(),
            )?
        }
        ReadOperation::NativeRange { .. } => {
            if children.len() != 1
                || children[0].sha256 != result.output_sha256
                || children[0].event.record.attempt.range != event.record.attempt.range
            {
                return Err(LineagePublicationError::Binding);
            }
            SupportSemantics::AllRequired
        }
        ReadOperation::Window {
            input,
            output_range,
            ..
        } => {
            window(event, result, input, *output_range, children)?;
            SupportSemantics::AllRequired
        }
        ReadOperation::ReadBackingRange { .. }
        | ReadOperation::MapExtents { .. }
        | ReadOperation::Interleave { .. } => {
            if result.selection.is_some() {
                return Err(LineagePublicationError::Binding);
            }
            SupportSemantics::AllRequired
        }
        ReadOperation::NativeZero { .. } if children.is_empty() => return Ok(Some(vec![])),
        _ => return Ok(None),
    };
    if children.is_empty() {
        return Err(LineagePublicationError::Binding);
    }
    Ok(Some(vec![SupportGroup::new(
        members::buffer_scope(event.record.attempt.range.length())?,
        semantics,
        children.iter().map(|child| child.member.clone()).collect(),
    )?]))
}

fn window(
    event: &Event,
    result: &NativeReadTraceSuccess,
    input: &OperationInput,
    output_range: ByteRange,
    children: &[Child],
) -> LineagePublicationResult<()> {
    let [child] = children else {
        return Err(LineagePublicationError::Binding);
    };
    let range = event.record.attempt.range;
    let start = input.range.start() + (range.start() - output_range.start());
    if result
        .selection
        .as_ref()
        .is_some_and(|selection| selection.branch != NativeReadSelectionBranch::Direct)
        || child.event.record.attempt.operation_id != input.operation_id
        || child.member.role() != input.role
        || child.event.record.attempt.range.start() != start
        || child.event.record.attempt.range.length() != range.length()
        || child.sha256 != result.output_sha256
    {
        return Err(LineagePublicationError::Binding);
    }
    Ok(())
}

fn recovery(
    event: &Event,
    children: &[Child],
    direct: Option<&OperationInput>,
    helpers: &[OperationInput],
    algorithm: &NativeAlgorithmRef,
    branch: NativeReadSelectionBranch,
    version: domain::structure::ObjectVersionId,
) -> LineagePublicationResult<SupportSemantics> {
    if branch == NativeReadSelectionBranch::Direct {
        let selected = children
            .first()
            .filter(|_| children.len() == 1)
            .ok_or(LineagePublicationError::Binding)?;
        let declared = direct.into_iter().chain(helpers.iter()).any(|input| {
            input.operation_id == selected.event.record.attempt.operation_id
                && input.role == selected.member.role()
                && input.range.start() <= selected.event.record.attempt.range.start()
                && input.range.end() >= selected.event.record.attempt.range.end()
        });
        let NativeTraceOutcome::Succeeded { result } = &event.record.outcome else {
            return Err(LineagePublicationError::Binding);
        };
        if !declared || selected.sha256 != result.output_sha256 {
            return Err(LineagePublicationError::Binding);
        }
        return Ok(SupportSemantics::AllRequired);
    }
    if !matches!(
        branch,
        NativeReadSelectionBranch::Xor
            | NativeReadSelectionBranch::Raid6P
            | NativeReadSelectionBranch::Raid6Q
            | NativeReadSelectionBranch::Raid6Pq
    ) {
        return Err(LineagePublicationError::Binding);
    }
    require_inputs(event, children, helpers)?;
    Ok(SupportSemantics::NativeRecovery {
        algorithm: algorithm.clone(),
        version_conditions: vec![version],
    })
}

fn require_inputs(
    event: &Event,
    children: &[Child],
    declared: &[OperationInput],
) -> LineagePublicationResult<()> {
    if children.iter().any(|child| {
        child.event.record.attempt.range != event.record.attempt.range
            || !declared.iter().any(|input| {
                input.operation_id == child.event.record.attempt.operation_id
                    && input.role == child.member.role()
                    && input.range.start() <= child.event.record.attempt.range.start()
                    && input.range.end() >= child.event.record.attempt.range.end()
            })
    }) {
        return Err(LineagePublicationError::Binding);
    }
    Ok(())
}
