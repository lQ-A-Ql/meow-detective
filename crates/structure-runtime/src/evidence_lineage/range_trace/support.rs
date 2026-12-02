use std::{path::Path, sync::atomic::AtomicBool};

use super::super::{preparation::LineagePreparation, LineagePublicationResult};
use super::spool::Spool;
use crate::structure_runtime::{
    native_read_trace::{NativeTraceOutcome, NativeTraceReader, VerifiedNativeTracePlan},
    ActivityDefinition,
};
use domain::structure::VerificationReceipt;

mod aggregate;
mod cache;
mod content;
mod groups;
mod members;

pub(super) fn prepare(
    activity: &ActivityDefinition,
    receipt: &VerificationReceipt,
    root: &Path,
    cancel: &AtomicBool,
    prepared: &mut LineagePreparation,
    spool: &Spool<'_>,
    reader: &NativeTraceReader,
) -> LineagePublicationResult<()> {
    spool.require_complete()?;
    let connection = persistence_sqlite::open_existing_case_read_only(&root.join("app.db"))?;
    let mut aggregate = aggregate::Aggregate::new(receipt);
    let mut cached: Option<(String, VerifiedNativeTracePlan)> = None;
    for order in 0..spool.events {
        evidence_core::reader::check_read_control(cancel, prepared.deadline_unix_ms())?;
        let _memory = spool.reserve()?;
        let event = spool.event_at(order)?;
        if !matches!(&event.record.outcome, NativeTraceOutcome::Succeeded { .. }) {
            continue;
        }
        if cached
            .as_ref()
            .is_none_or(|(digest, _)| digest != &event.record.plan_record_sha256)
        {
            drop(cached.take());
            cached = Some((
                event.record.plan_record_sha256.clone(),
                reader.plan_for(&event.record)?,
            ));
        }
        let plan = &cached
            .as_ref()
            .ok_or(super::super::LineagePublicationError::Binding)?
            .1;
        if let Some(mut value) = content::build(
            activity,
            receipt,
            prepared,
            spool,
            &event,
            plan,
            &connection,
        )? {
            if event.record.attempt.parent_sequence.is_none() {
                value.aggregate = aggregate.append(activity, prepared, &event, &value.fact)?;
                spool.require_content(event.record.attempt.sequence)?;
            }
            spool.write_content(event.record.attempt.sequence, &value)?;
        } else if event.record.attempt.parent_sequence.is_none() {
            aggregate.incomplete();
        }
    }
    aggregate.finish()?;
    for order in (0..spool.events).rev() {
        evidence_core::reader::check_read_control(cancel, prepared.deadline_unix_ms())?;
        let _memory = spool.reserve()?;
        let event = spool.event_at(order)?;
        if !spool.is_required(event.record.attempt.sequence)? {
            continue;
        }
        let Some(content) = spool.optional_content(event.record.attempt.sequence)? else {
            return Err(super::super::LineagePublicationError::Binding);
        };
        for dependency in &content.dependencies {
            let child = spool.event(*dependency)?;
            if child.order >= event.order {
                return Err(super::super::LineagePublicationError::Binding);
            }
            spool.require_content(*dependency)?;
        }
        if let Some(fact) = content.aggregate {
            prepared.push(
                fact.version,
                fact.relation,
                fact.verification,
                None,
                fact.record,
            )?;
        }
        if content.emit {
            let fact = content.fact;
            prepared.push(
                fact.version,
                fact.relation,
                fact.verification,
                None,
                fact.record,
            )?;
        }
    }
    Ok(())
}
