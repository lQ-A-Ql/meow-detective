use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, OnceLock, Weak,
    },
};

use super::{
    registry::{RegistryState, TaskEntry, TaskRegistry},
    TaskManager,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskCancellationReason {
    Parent,
    Consumers,
}

#[derive(Debug, thiserror::Error)]
pub enum TaskCancellationError {
    #[error("the parent task is not registered")]
    ParentUnavailable,
    #[error("the cancellation scope belongs to another task registration or attempt")]
    StaleAttempt,
    #[error("a cancellation child must have at least one consumer")]
    EmptyConsumers,
    #[error("the cancellation child is already registered: {0}")]
    DuplicateChild(String),
}

#[derive(Clone)]
pub struct TaskCancellationScope {
    registry: Arc<TaskRegistry>,
    task_id: String,
    attempt_key: String,
    registration: Arc<ScopeRegistration>,
}

pub(super) struct ScopeRegistration {
    registry: Weak<TaskRegistry>,
    task_id: String,
    root: OnceLock<Weak<()>>,
}

pub struct TaskCancellationChild {
    registry: Arc<TaskRegistry>,
    task_id: String,
    registration: Weak<()>,
    work_key: String,
    token: Arc<AtomicBool>,
    parent: Arc<AtomicBool>,
}

pub(super) struct CancellationState {
    attempt_key: String,
    cancelled: BTreeSet<String>,
    children: BTreeMap<String, ChildEntry>,
}

struct ChildEntry {
    consumers: BTreeSet<String>,
    token: Arc<AtomicBool>,
}

impl CancellationState {
    pub(super) fn cancel_children(&self) {
        for child in self.children.values() {
            child.token.store(true, Ordering::Release);
        }
    }

    fn cancel_consumers(&mut self, targets: &BTreeSet<String>) {
        self.cancelled.extend(targets.iter().cloned());
        for child in self.children.values() {
            if child.consumers.is_subset(&self.cancelled) {
                child.token.store(true, Ordering::Release);
            }
        }
    }
}

impl TaskManager {
    pub fn cancellation_scope(&self, task_id: &str, attempt_key: &str) -> TaskCancellationScope {
        let registration = Arc::new(ScopeRegistration {
            registry: Arc::downgrade(&self.registry),
            task_id: task_id.into(),
            root: OnceLock::new(),
        });
        let mut registry = self
            .registry
            .state
            .lock()
            .expect("task registry lock poisoned");
        if let Some(entry) = registry.tasks.get(task_id) {
            registration.bind(&entry.registration);
        } else {
            registry
                .pending_cancellation
                .entry(task_id.into())
                .or_default()
                .push(Arc::downgrade(&registration));
        }
        TaskCancellationScope {
            registry: Arc::clone(&self.registry),
            task_id: task_id.into(),
            attempt_key: attempt_key.into(),
            registration,
        }
    }

    /// No active, bound matching attempt means the persisted intent must be synchronized later.
    pub fn cancel_consumers(
        &self,
        task_id: &str,
        attempt_key: &str,
        targets: &BTreeSet<String>,
    ) -> bool {
        let mut registry = self
            .registry
            .state
            .lock()
            .expect("task registry lock poisoned");
        let Some(entry) = registry.tasks.get_mut(task_id) else {
            return false;
        };
        let Some(state) = &mut entry.cancellation else {
            return false;
        };
        if state.attempt_key != attempt_key {
            return false;
        }
        state.cancel_consumers(targets);
        true
    }
}

impl TaskCancellationScope {
    pub fn synchronize_cancelled(
        &self,
        targets: &BTreeSet<String>,
    ) -> Result<(), TaskCancellationError> {
        let mut registry = self
            .registry
            .state
            .lock()
            .expect("task registry lock poisoned");
        let entry = self.entry(&mut registry)?;
        entry
            .cancellation
            .as_mut()
            .expect("bound cancellation scope")
            .cancel_consumers(targets);
        Ok(())
    }

    pub fn register_child(
        &self,
        work_key: &str,
        consumers: &BTreeSet<String>,
    ) -> Result<TaskCancellationChild, TaskCancellationError> {
        if consumers.is_empty() {
            return Err(TaskCancellationError::EmptyConsumers);
        }
        let mut registry = self
            .registry
            .state
            .lock()
            .expect("task registry lock poisoned");
        let entry = self.entry(&mut registry)?;
        let state = entry
            .cancellation
            .as_mut()
            .expect("bound cancellation scope");
        if state.children.contains_key(work_key) {
            return Err(TaskCancellationError::DuplicateChild(work_key.into()));
        }
        let token = Arc::new(AtomicBool::new(
            entry.cancel_token.load(Ordering::Acquire) || consumers.is_subset(&state.cancelled),
        ));
        state.children.insert(
            work_key.into(),
            ChildEntry {
                consumers: consumers.clone(),
                token: Arc::clone(&token),
            },
        );
        Ok(TaskCancellationChild {
            registry: Arc::clone(&self.registry),
            task_id: self.task_id.clone(),
            registration: Arc::downgrade(&entry.registration),
            work_key: work_key.into(),
            token,
            parent: Arc::clone(&entry.cancel_token),
        })
    }

    pub fn cancel(&self) -> Result<(), TaskCancellationError> {
        let mut registry = self
            .registry
            .state
            .lock()
            .expect("task registry lock poisoned");
        self.entry(&mut registry)?.cancel();
        Ok(())
    }

    fn entry<'a>(
        &self,
        registry: &'a mut RegistryState,
    ) -> Result<&'a mut TaskEntry, TaskCancellationError> {
        let entry = registry
            .tasks
            .get_mut(&self.task_id)
            .ok_or(TaskCancellationError::ParentUnavailable)?;
        let bound = self
            .registration
            .root
            .get()
            .expect("registered parent must bind its cancellation scopes");
        if !bound.ptr_eq(&Arc::downgrade(&entry.registration)) {
            return Err(TaskCancellationError::StaleAttempt);
        }
        if entry
            .cancellation
            .as_ref()
            .is_some_and(|state| state.attempt_key != self.attempt_key)
        {
            return Err(TaskCancellationError::StaleAttempt);
        }
        entry.cancellation.get_or_insert_with(|| CancellationState {
            attempt_key: self.attempt_key.clone(),
            cancelled: BTreeSet::new(),
            children: BTreeMap::new(),
        });
        Ok(entry)
    }
}

impl ScopeRegistration {
    pub(super) fn bind(&self, registration: &Arc<()>) {
        self.root
            .set(Arc::downgrade(registration))
            .expect("cancellation scope registration must bind once");
    }
}

impl Drop for ScopeRegistration {
    fn drop(&mut self) {
        if self.root.get().is_some() {
            return;
        }
        let Some(registry) = self.registry.upgrade() else {
            return;
        };
        let mut registry = registry.state.lock().expect("task registry lock poisoned");
        if let Some(pending) = registry.pending_cancellation.get_mut(&self.task_id) {
            pending.retain(|scope| scope.strong_count() > 0);
            if pending.is_empty() {
                registry.pending_cancellation.remove(&self.task_id);
            }
        }
    }
}

impl TaskCancellationChild {
    pub fn cancel_token(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.token)
    }

    pub fn reason(&self) -> Option<TaskCancellationReason> {
        if self.parent.load(Ordering::Acquire) {
            Some(TaskCancellationReason::Parent)
        } else if self.token.load(Ordering::Acquire) {
            Some(TaskCancellationReason::Consumers)
        } else {
            None
        }
    }
}

impl Drop for TaskCancellationChild {
    fn drop(&mut self) {
        let mut registry = self
            .registry
            .state
            .lock()
            .expect("task registry lock poisoned");
        let Some(entry) = registry.tasks.get_mut(&self.task_id) else {
            return;
        };
        if !self
            .registration
            .ptr_eq(&Arc::downgrade(&entry.registration))
        {
            return;
        }
        let Some(state) = &mut entry.cancellation else {
            return;
        };
        if state
            .children
            .get(&self.work_key)
            .is_some_and(|child| Arc::ptr_eq(&child.token, &self.token))
        {
            state.children.remove(&self.work_key);
        }
    }
}
