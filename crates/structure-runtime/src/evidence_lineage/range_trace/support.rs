use std::sync::atomic::AtomicBool;

use super::super::{preparation::LineagePreparation, LineagePublicationResult};
use super::spool::Spool;
use crate::structure_runtime::{
    native_read_trace::{NativeTraceOutcome, NativeTraceReader},
    ActivityDefinition,
};
use domain::structure::VerificationReceipt;

mod aggregate;
mod cache;
mod content;
mod groups;
mod members;
mod observed;

pub(super) fn prepare(
    activity: &ActivityDefinition,
    receipt: &VerificationReceipt,
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    cancel: &AtomicBool,
    prepared: &mut LineagePreparation,
    spool: &Spool<'_>,
    reader: &mut NativeTraceReader,
) -> LineagePublicationResult<()> {
    spool.require_complete()?;
    spool.validate()?;
    let budget = spool.preparation_budget()?;
    let mut aggregate = aggregate::Aggregate::new(receipt);
    for order in 0..spool.events {
        if order % 1024 == 0 {
            spool.validate()?;
        }
        evidence_core::reader::check_read_control(cancel, prepared.deadline_unix_ms())?;
        let event = spool.event_at(order)?;
        if !matches!(&event.record.outcome, NativeTraceOutcome::Succeeded { .. }) {
            continue;
        }
        let plan = reader.plan_for(&event.record)?;
        if let Some(mut value) = content::build(
            activity, receipt, prepared, &budget, &event, &plan, connection,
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
    spool.validate()?;
    for order in (0..spool.events).rev() {
        if order % 1024 == 0 {
            spool.validate()?;
        }
        evidence_core::reader::check_read_control(cancel, prepared.deadline_unix_ms())?;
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
            prepared.push_fact(super::super::encoded_fact::EncodedLineageFact::encode(
                super::super::pages::PreparedFact {
                    coverage: None,
                    ..fact
                },
            )?)?;
        }
        if content.emit {
            let fact = content.fact;
            prepared.push_fact(super::super::encoded_fact::EncodedLineageFact::encode(
                super::super::pages::PreparedFact {
                    coverage: None,
                    ..fact
                },
            )?)?;
        }
    }
    spool.validate()?;
    Ok(())
}
