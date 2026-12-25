use persistence_sqlite::repositories::RunBindingProgress;
use persistence_sqlite::repositories::StructureRunRepo;

use super::{coordinator::Coordinator, BindingContext, BindingDecision, BindingPage, RuntimeError};

impl Coordinator<'_> {
    pub(super) fn bind_operation(
        &mut self,
        adapter: String,
        operation: String,
        anchor: String,
        pending: Option<String>,
    ) -> Result<(), RuntimeError> {
        let repository = StructureRunRepo::new(&*self.start.connection);
        let progress =
            repository.binding_progress(self.start.owner, &adapter, &operation, &anchor)?;
        if progress.complete && pending.is_none() {
            return Ok(());
        }
        self.retire_completed_window()?;
        let limit = self.window_limit() - self.dag.node_count();
        let entry = self
            .capabilities
            .get(&anchor)?
            .ok_or(RuntimeError::InvalidDefinition)?;
        if limit == 0 {
            self.frontier.push(&entry.capability)?;
            return Ok(());
        }
        let page = self.load_binding_page(
            &adapter,
            &operation,
            &anchor,
            pending.as_deref(),
            &progress,
            limit,
        )?;
        if matches!(page.decision, BindingDecision::Deferred) {
            let entry = self
                .capabilities
                .get(&anchor)?
                .ok_or(RuntimeError::InvalidDefinition)?;
            self.frontier.push(&entry.capability)?;
            return Ok(());
        }
        if matches!(page.decision, BindingDecision::AwaitInventory) {
            self.target_control
                .window
                .awaiting_inventory
                .insert((adapter, operation, anchor));
            return Ok(());
        }
        let save = !matches!(page.decision, BindingDecision::RequiresEvidence { .. });
        self.target_control.window.binding = save.then(|| {
            (
                adapter.clone(),
                operation.clone(),
                anchor.clone(),
                RunBindingProgress {
                    next_position: page.next_position.unwrap_or(progress.next_position),
                    complete: page.next_position.is_none(),
                },
            )
        });
        let bound = matches!(page.decision, BindingDecision::Bound(_));
        let outcome =
            self.apply_binding(page.decision, adapter, operation, anchor.clone(), pending);
        if outcome.is_ok() && save && !bound {
            super::persistence::register(
                &mut self.start,
                &self.activity_run_id,
                &self.dag,
                &Default::default(),
                self.target_control.window.binding.as_ref(),
            )?;
        }
        self.target_control.window.binding = None;
        outcome?;
        self.sample_window();
        if page.next_position.is_some() {
            let entry = self
                .capabilities
                .get(&anchor)?
                .ok_or(RuntimeError::InvalidDefinition)?;
            self.frontier.push(&entry.capability)?;
        }
        Ok(())
    }

    fn load_binding_page(
        &mut self,
        adapter: &str,
        operation: &str,
        anchor: &str,
        pending: Option<&str>,
        progress: &RunBindingProgress,
        limit: usize,
    ) -> Result<BindingPage, RuntimeError> {
        let entry = self
            .capabilities
            .get(anchor)?
            .ok_or(RuntimeError::InvalidDefinition)?;
        let page = self
            .start
            .registry
            .get(adapter, operation)
            .ok_or(RuntimeError::MissingOperation)?
            .bind_page(
                &BindingContext {
                    request: self.start.request,
                    changed: entry,
                    capabilities: &self.capabilities,
                    admitted_captures: &self.authorized_captures,
                    source_queries: Some(&super::SourceBindingQueries {
                        connection: persistence_sqlite::CaseReadAccess::read(
                            &*self.start.connection,
                        ),
                        case_root: self.start.case_root,
                        owner: self.start.owner,
                        cancel: self.start.cancel,
                        target_ids: &self.target_control.resolved.target_ids,
                        settling_inventory: self.target_control.window.settling_inventory,
                    }),
                },
                progress.next_position,
                limit.min(self.start.request.resource_policy.page_rows as usize),
            );
        match page {
            Ok(page) => Ok(page),
            Err(RuntimeError::Target(failure)) => Ok(BindingPage {
                decision: self.binding_failure(anchor, pending, failure)?,
                next_position: None,
            }),
            Err(error) => Err(error),
        }
    }
}
