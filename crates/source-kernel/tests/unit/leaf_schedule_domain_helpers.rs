use super::*;
use crate::source_runtime::leaf_schedule::{ClassSnapshot, GoalSnapshot};

impl DomainQueue {
    pub(crate) fn snapshot(&self) -> [ClassSnapshot; 3] {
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
