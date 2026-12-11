use super::super::super::{LineagePublicationError, LineagePublicationResult};
use super::super::spool::{Content, Event, PreparationBudget};
use crate::structure_runtime::native_read_trace::NativeTraceOutcome;
use domain::{
    evidence_lineage::{EvidenceRef, EvidenceScope, SupportMember},
    structure::{ByteRange, ByteRangeSet},
};
use serde::Serialize;

#[derive(Serialize)]
pub(super) struct Child {
    pub event: Event,
    pub member: SupportMember,
    pub sha256: String,
}

pub(super) fn children(
    budget: &PreparationBudget<'_, '_>,
    event: &Event,
) -> LineagePublicationResult<Option<Vec<Child>>> {
    let spool = budget.spool();
    let NativeTraceOutcome::Succeeded { result } = &event.record.outcome else {
        return Err(LineagePublicationError::Binding);
    };
    let mut values = Vec::new();
    let mut known = true;
    let mut bytes = 2usize;
    let mut visit = |child: Event| {
        let NativeTraceOutcome::Succeeded { result } = &child.record.outcome else {
            return Ok(());
        };
        if child.order >= event.order
            || child.record.attempt.parent_sequence != Some(event.record.attempt.sequence)
        {
            return Err(LineagePublicationError::Binding);
        }
        let Some(content) = spool.optional_content(child.record.attempt.sequence)? else {
            known = false;
            return Ok(());
        };
        require_plan(event, &child, &content)?;
        let member = SupportMember::new(
            EvidenceRef::assertion(content.fact.version.identity().clone())?,
            child.record.attempt.role.clone(),
            buffer_scope(child.record.attempt.range.length())?,
            child.record.attempt.slot,
        )?;
        let value = Child {
            sha256: result.output_sha256.clone(),
            member,
            event: child,
        };
        bytes = bytes
            .checked_add(serde_json::to_vec(&value)?.len() + 1)
            .ok_or(LineagePublicationError::Binding)?;
        spool.require_size(bytes)?;
        values.push(value);
        Ok(())
    };
    if let Some(selection) = &result.selection {
        for selected in &selection.inputs {
            let child = spool.event(selected.sequence)?;
            if child.record.attempt.role != selected.role
                || child.record.attempt.slot != selected.slot
                || !matches!(&child.record.outcome, NativeTraceOutcome::Succeeded { .. })
            {
                return Err(LineagePublicationError::Binding);
            }
            visit(child)?;
        }
    } else {
        budget.children(event.record.attempt.sequence, visit)?;
    }
    Ok(known.then_some(values))
}

fn require_plan(parent: &Event, child: &Event, content: &Content) -> LineagePublicationResult<()> {
    if child.record.attempt.plan_sha256 == parent.record.attempt.plan_sha256 {
        return Ok(());
    }
    let expansion = content
        .expansion
        .as_ref()
        .ok_or(LineagePublicationError::Binding)?;
    if expansion.selected.sha256 != parent.record.attempt.plan_sha256
        || expansion.entry_operation_id != parent.record.attempt.operation_id
        || expansion.output_range != parent.record.attempt.range
        || child.record.attempt.range != expansion.output_range
        || child.record.attempt.operation_id != content.root_operation_id
    {
        return Err(LineagePublicationError::Binding);
    }
    Ok(())
}

pub(super) fn buffer_scope(length: u64) -> LineagePublicationResult<EvidenceScope> {
    Ok(EvidenceScope::bytes(
        ByteRangeSet::full(length).map_err(|_| LineagePublicationError::Binding)?,
    )?)
}

pub(super) fn buffer_part(
    length: u64,
    range: ByteRange,
) -> LineagePublicationResult<EvidenceScope> {
    Ok(EvidenceScope::bytes(
        ByteRangeSet::new(length, [range]).map_err(|_| LineagePublicationError::Binding)?,
    )?)
}
