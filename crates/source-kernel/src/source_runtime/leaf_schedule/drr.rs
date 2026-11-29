use std::collections::{BTreeMap, VecDeque};

use domain::structure::ReadPriority;

use super::{model::Work, ClassSnapshot, GoalId, GoalSnapshot, TicketId, LEAF_QUANTUM_BYTES};

const PRIORITIES: [ReadPriority; 3] = [
    ReadPriority::Interactive,
    ReadPriority::Normal,
    ReadPriority::Deferred,
];
const WEIGHTS: [u64; 3] = [8, 4, 1];

#[derive(Debug, Clone)]
pub(super) struct Charge {
    pub priority: ReadPriority,
    pub goal: GoalId,
    pub estimate: u64,
    class_epoch: u128,
    goal_epoch: u128,
}

#[derive(Default)]
struct GoalQueue {
    deficit: i128,
    open: bool,
    epoch: u128,
    items: VecDeque<TicketId>,
}

#[derive(Default)]
struct ClassQueue {
    deficit: i128,
    open: bool,
    epoch: u128,
    order: VecDeque<GoalId>,
    goals: BTreeMap<GoalId, GoalQueue>,
}

impl ClassQueue {
    fn prune(&mut self, goal: &GoalId) {
        if self
            .goals
            .get(goal)
            .is_some_and(|flow| flow.items.is_empty())
        {
            self.goals.remove(goal);
            self.order.retain(|known| known != goal);
        }
        if self.goals.is_empty() {
            self.deficit = 0;
            self.open = false;
        }
    }
}

#[derive(Default)]
pub(super) struct DomainQueue {
    classes: [ClassQueue; 3],
    cursor: usize,
    epoch: u128,
}

impl DomainQueue {
    pub fn enqueue(&mut self, id: TicketId, priority: ReadPriority, goal: GoalId, front: bool) {
        self.epoch = self.epoch.checked_add(1).expect("queue epoch exhausted");
        let class = &mut self.classes[rank(priority)];
        if class.goals.is_empty() {
            class.epoch = self.epoch;
        }
        let flow = class.goals.entry(goal.clone()).or_insert_with(|| {
            class.order.push_back(goal);
            GoalQueue {
                epoch: self.epoch,
                ..Default::default()
            }
        });
        if front {
            flow.items.push_front(id);
        } else {
            flow.items.push_back(id);
        }
    }

    pub fn remove(&mut self, id: TicketId, priority: ReadPriority, goal: &GoalId) {
        let class = &mut self.classes[rank(priority)];
        let flow = class.goals.get_mut(goal).expect("queued goal exists");
        let position = flow
            .items
            .iter()
            .position(|known| *known == id)
            .expect("queued ticket belongs to its goal");
        flow.items.remove(position);
        class.prune(goal);
    }

    pub fn has_pending(&self) -> bool {
        self.classes.iter().any(|class| !class.goals.is_empty())
    }

    pub fn select(
        &mut self,
        items: &BTreeMap<TicketId, Work>,
        max_steps: usize,
    ) -> Option<(TicketId, Charge)> {
        if !self.has_pending() {
            return None;
        }
        for _ in 0..max_steps {
            let index = self.cursor;
            let class = &mut self.classes[index];
            let Some(goal) = class.order.front().cloned() else {
                self.cursor = (index + 1) % 3;
                continue;
            };
            if !class.open {
                class.deficit += i128::from(WEIGHTS[index] * LEAF_QUANTUM_BYTES);
                class.open = true;
            }
            let flow = class.goals.get_mut(&goal).expect("active goal exists");
            let id = *flow.items.front().expect("active goal has queued work");
            let estimate = items[&id].request.estimated_service_bytes;
            let cost = i128::from(estimate);
            if class.deficit < cost {
                class.open = false;
                self.cursor = (index + 1) % 3;
                continue;
            }
            if !flow.open {
                flow.deficit += i128::from(LEAF_QUANTUM_BYTES);
                flow.open = true;
            }
            if flow.deficit < cost {
                flow.open = false;
                class.order.rotate_left(1);
                continue;
            }
            let charge = Charge {
                priority: PRIORITIES[index],
                goal: goal.clone(),
                estimate,
                class_epoch: class.epoch,
                goal_epoch: flow.epoch,
            };
            class.deficit -= cost;
            flow.deficit -= cost;
            flow.items.pop_front();
            class.prune(&goal);
            if class.goals.is_empty() {
                self.cursor = (index + 1) % 3;
            }
            return Some((id, charge));
        }
        None
    }

    pub fn settle(&mut self, charge: &Charge, actual_service_bytes: u64) {
        let delta = i128::from(charge.estimate) - i128::from(actual_service_bytes);
        let class = &mut self.classes[rank(charge.priority)];
        // Empty queues discard old credit and debt, including late completions.
        if class.epoch != charge.class_epoch || class.goals.is_empty() {
            return;
        }
        class.deficit += delta;
        if let Some(flow) = class.goals.get_mut(&charge.goal) {
            if flow.epoch == charge.goal_epoch {
                flow.deficit += delta;
            }
        }
    }

    pub fn snapshot(&self) -> [ClassSnapshot; 3] {
        std::array::from_fn(|index| {
            let class = &self.classes[index];
            ClassSnapshot {
                priority: PRIORITIES[index],
                deficit_bytes: class.deficit,
                goals: class
                    .order
                    .iter()
                    .map(|goal| {
                        let flow = &class.goals[goal];
                        GoalSnapshot {
                            goal: goal.clone(),
                            deficit_bytes: flow.deficit,
                            queued: flow.items.len(),
                        }
                    })
                    .collect(),
            }
        })
    }
}

fn rank(priority: ReadPriority) -> usize {
    match priority {
        ReadPriority::Interactive => 0,
        ReadPriority::Normal => 1,
        ReadPriority::Deferred => 2,
    }
}
