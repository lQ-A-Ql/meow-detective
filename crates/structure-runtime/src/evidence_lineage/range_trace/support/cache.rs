use domain::{
    evidence_lineage::{EvidenceRef, SupportGroup, SupportMember, SupportSemantics},
    structure::ByteRange,
};

use super::super::super::{LineagePublicationError, LineagePublicationResult};
use super::super::spool::{Content, Event, Spool};
use super::members;
use crate::structure_runtime::native_read_trace::NativeTraceOutcome;

pub(super) enum CachedContent {
    Reused(Box<Content>),
    Partial(Box<SupportGroup>, u64),
}

pub(super) fn resolve(
    spool: &Spool<'_>,
    event: &Event,
    previous: u64,
) -> LineagePublicationResult<Option<CachedContent>> {
    let producer = spool.event(previous)?;
    let prior = &producer.record.attempt;
    let attempt = &event.record.attempt;
    let (
        NativeTraceOutcome::Succeeded { result: output },
        NativeTraceOutcome::Succeeded { result },
    ) = (&producer.record.outcome, &event.record.outcome)
    else {
        return Err(LineagePublicationError::Binding);
    };
    if producer.order >= event.order
        || prior.plan_sha256 != attempt.plan_sha256
        || prior.operation_id != attempt.operation_id
        || prior.range.start() > attempt.range.start()
        || prior.range.end() < attempt.range.end()
    {
        return Err(LineagePublicationError::Binding);
    }
    let Some(mut content) = spool.optional_content(previous)? else {
        return Ok(None);
    };
    if prior.range == attempt.range {
        if output.output_sha256 != result.output_sha256 {
            return Err(LineagePublicationError::Binding);
        }
        content.emit = false;
        content.aggregate = None;
        content.dependencies = vec![previous];
        return Ok(Some(CachedContent::Reused(Box::new(content))));
    }
    let part = ByteRange::new(
        attempt.range.start() - prior.range.start(),
        attempt.range.length(),
    )
    .map_err(|_| LineagePublicationError::Binding)?;
    Ok(Some(CachedContent::Partial(
        Box::new(SupportGroup::new(
            members::buffer_scope(attempt.range.length())?,
            SupportSemantics::AllRequired,
            vec![SupportMember::new(
                EvidenceRef::assertion(content.fact.version.identity().clone())?,
                "cached-output",
                members::buffer_part(prior.range.length(), part)?,
                attempt.slot,
            )?],
        )?),
        previous,
    )))
}
