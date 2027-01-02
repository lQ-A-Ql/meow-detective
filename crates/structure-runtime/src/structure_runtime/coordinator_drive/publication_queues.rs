use std::collections::VecDeque;

use super::super::{
    completion_fence::PendingPublication, coordinator::Coordinator,
    investigation_task::PendingInvestigation, lineage_completion::PageAdvance, RuntimeError,
};
use domain::structure::{CancellationScope, TargetFailure};

#[derive(Default)]
pub(super) struct PublicationQueues {
    pub(super) canonical: VecDeque<Box<PendingPublication>>,
    pub(super) investigations: VecDeque<Box<PendingInvestigation>>,
    investigation_turn: bool,
    recovery_turn: bool,
    small_turn: bool,
}

impl PublicationQueues {
    fn next_publication(&mut self) -> Option<Box<PendingPublication>> {
        // A short publication can unlock a volume or a parser while a large
        // archive is still being written. Reserve alternate turns for FIFO.
        self.small_turn = !self.small_turn;
        if self.small_turn {
            if let Some(pos) = self
                .canonical
                .iter()
                .position(|task| !task.uses_private_archive())
            {
                return self.canonical.remove(pos);
            }
        }
        self.canonical.pop_front()
    }

    pub(super) fn len(&self) -> usize {
        self.canonical.len() + self.investigations.len()
    }

    pub(super) fn cancel(&mut self, runtime: &mut Coordinator<'_>) {
        *self = Self::default();
        runtime.recovery = Default::default();
        for key in std::mem::take(&mut runtime.publishing) {
            runtime.withhold_output(
                &key,
                TargetFailure::Cancelled {
                    scope: CancellationScope::Run,
                },
            );
        }
    }

    pub(super) fn advance(
        &mut self,
        runtime: &mut Coordinator<'_>,
        namespace_writer_outstanding: bool,
        idle_boundary: bool,
    ) -> Result<bool, RuntimeError> {
        if idle_boundary {
            source_kernel::resources::reclaim_idle();
        }
        let recovering = runtime.recovery.resident() != 0;
        if self.investigation_turn || (self.canonical.is_empty() && !recovering) {
            if let Some(mut task) = self.investigations.pop_front() {
                self.investigation_turn = false;
                return match task.advance(runtime, idle_boundary)? {
                    PageAdvance::Complete => Ok(true),
                    step => {
                        self.investigations.push_back(task);
                        Ok(matches!(step, PageAdvance::Advanced))
                    }
                };
            }
        }
        self.investigation_turn = true;
        if recovering && (self.recovery_turn || self.canonical.is_empty()) {
            self.recovery_turn = false;
            return runtime.advance_recovery(namespace_writer_outstanding, idle_boundary);
        }
        let Some(task) = self.next_publication() else {
            return Ok(true);
        };
        self.recovery_turn = true;
        let mut pending = Some(task);
        let (advanced, investigation) = runtime.advance_publication(
            &mut pending,
            namespace_writer_outstanding,
            idle_boundary,
        )?;
        self.investigations.extend(investigation);
        if let Some(task) = pending {
            // Keep one active private archive warm. The coordinator still polls
            // completions, cancellation, investigation and recovery every turn.
            // A blocked writer must release its place to unrelated work.
            if advanced && task.uses_private_archive() {
                self.canonical.push_front(task);
            } else {
                self.canonical.push_back(task);
            }
        }
        Ok(advanced)
    }
}
