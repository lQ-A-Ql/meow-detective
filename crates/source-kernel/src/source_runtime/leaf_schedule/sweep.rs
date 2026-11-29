use std::collections::{BTreeMap, BTreeSet};

use domain::structure::ByteRange;

use super::{ConsumerTarget, LeafConsumer, LeafReadKey, LeafScheduleError};

#[derive(Debug, Clone, Copy)]
pub struct SweepBudget {
    pub max_inputs: usize,
    /// F: number of nonempty elementary intervals generated across all keys.
    pub max_fragments: usize,
    /// Total (fragment, distinct consumer target) output associations.
    pub max_output_links: usize,
}

#[derive(Debug, Clone)]
pub struct LeafRangeDemand {
    pub key: LeafReadKey,
    pub range: ByteRange,
    pub consumer: LeafConsumer,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeafInterval {
    pub key: LeafReadKey,
    pub range: ByteRange,
    pub consumers: Vec<LeafConsumer>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SweepResult {
    pub intervals: Vec<LeafInterval>,
    pub output_links: usize,
}

#[derive(Default)]
struct Event {
    ends: Vec<usize>,
    starts: Vec<usize>,
}

struct Group {
    key: LeafReadKey,
    events: BTreeMap<u64, Event>,
    consumers: BTreeMap<ConsumerTarget, LeafConsumer>,
}

pub fn sweep_leaf_ranges(
    inputs: &[LeafRangeDemand],
    budget: SweepBudget,
) -> Result<SweepResult, LeafScheduleError> {
    if inputs.len() > budget.max_inputs {
        return Err(LeafScheduleError::BudgetExceeded("sweep_inputs"));
    }
    inputs
        .len()
        .checked_mul(2)
        .ok_or(LeafScheduleError::BudgetExceeded("sweep_events"))?;
    let mut groups = BTreeMap::<String, Group>::new();
    for (index, input) in inputs.iter().enumerate() {
        if input.range.is_empty() {
            return Err(LeafScheduleError::EmptyRange);
        }
        let group = groups
            .entry(input.key.id().into())
            .or_insert_with(|| Group {
                key: input.key.clone(),
                events: BTreeMap::new(),
                consumers: BTreeMap::new(),
            });
        if let Some(known) = group.consumers.get(&input.consumer.target) {
            if known != &input.consumer {
                return Err(LeafScheduleError::ConsumerConflict);
            }
        } else {
            group
                .consumers
                .insert(input.consumer.target.clone(), input.consumer.clone());
        }
        group
            .events
            .entry(input.range.start())
            .or_default()
            .starts
            .push(index);
        group
            .events
            .entry(input.range.end())
            .or_default()
            .ends
            .push(index);
    }
    let mut result = SweepResult {
        intervals: Vec::new(),
        output_links: 0,
    };
    for group in groups.into_values() {
        sweep_group(inputs, group, budget, &mut result)?;
    }
    Ok(result)
}

fn sweep_group(
    inputs: &[LeafRangeDemand],
    mut group: Group,
    budget: SweepBudget,
    result: &mut SweepResult,
) -> Result<(), LeafScheduleError> {
    let mut active = BTreeMap::<ConsumerTarget, BTreeSet<usize>>::new();
    let mut previous = None;
    for (position, event) in std::mem::take(&mut group.events) {
        if let Some(start) = previous {
            if start < position && !active.is_empty() {
                emit(&group, start, position, &active, budget, result)?;
            }
        }
        // Emit [previous, position), then remove ends before adding starts.
        for index in event.ends {
            let target = &inputs[index].consumer.target;
            let members = active.get_mut(target).expect("sweep end has a start");
            assert!(
                members.remove(&index),
                "sweep end belongs to an active range"
            );
            if members.is_empty() {
                active.remove(target);
            }
        }
        for index in event.starts {
            active
                .entry(inputs[index].consumer.target.clone())
                .or_default()
                .insert(index);
        }
        previous = Some(position);
    }
    assert!(active.is_empty(), "all sweep intervals have an end");
    Ok(())
}

fn emit(
    group: &Group,
    start: u64,
    end: u64,
    active: &BTreeMap<ConsumerTarget, BTreeSet<usize>>,
    budget: SweepBudget,
    result: &mut SweepResult,
) -> Result<(), LeafScheduleError> {
    if result.intervals.len() >= budget.max_fragments {
        return Err(LeafScheduleError::BudgetExceeded("sweep_fragments"));
    }
    let links = result
        .output_links
        .checked_add(active.len())
        .filter(|links| *links <= budget.max_output_links)
        .ok_or(LeafScheduleError::BudgetExceeded("sweep_output_links"))?;
    let range = ByteRange::new(start, end - start)?;
    let consumers = active
        .keys()
        .map(|target| group.consumers[target].clone())
        .collect();
    result.intervals.push(LeafInterval {
        key: group.key.clone(),
        range,
        consumers,
    });
    result.output_links = links;
    Ok(())
}
