//! Shared task identity, admission, cancellation and completion registry.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};

use super::cancellation::{CancellationState, ScopeRegistration};

pub type TaskResult = Result<(), String>;

const MAX_COMPLETED_RESULTS: usize = 1_024;

pub(super) struct TaskEntry {
    pub(super) cancel_token: Arc<AtomicBool>,
    pub(super) scope: Option<TaskScope>,
    pub(super) registration: Arc<()>,
    pub(super) cancellation: Option<CancellationState>,
}

impl TaskEntry {
    pub(super) fn cancel(&self) {
        self.cancel_token.store(true, Ordering::Release);
        if let Some(state) = &self.cancellation {
            state.cancel_children();
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskScope {
    pub(super) case_id: String,
    pub(super) sources: BTreeSet<String>,
    pub(super) group_id: String,
}

impl TaskScope {
    pub fn case(case_id: impl Into<String>, group_id: impl Into<String>) -> Self {
        Self {
            case_id: case_id.into(),
            sources: BTreeSet::new(),
            group_id: group_id.into(),
        }
    }

    pub fn data_source(
        case_id: impl Into<String>,
        data_source_id: impl Into<String>,
        group_id: impl Into<String>,
    ) -> Self {
        Self::sources(case_id, BTreeSet::from([data_source_id.into()]), group_id)
    }

    pub fn sources(
        case_id: impl Into<String>,
        sources: BTreeSet<String>,
        group_id: impl Into<String>,
    ) -> Self {
        Self {
            case_id: case_id.into(),
            sources,
            group_id: group_id.into(),
        }
    }
}

#[derive(Debug)]
pub enum TaskRegistrationError {
    UpdateInProgress,
    DuplicateTaskId(String),
    RetiredCase(String),
    RetiredDataSource {
        case_id: String,
        data_source_id: String,
    },
    Spawn(std::io::Error),
    HeavyQueueClosed(String),
}

impl fmt::Display for TaskRegistrationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UpdateInProgress => write!(formatter, "application update is in progress"),
            Self::DuplicateTaskId(task_id) => {
                write!(formatter, "background task '{task_id}' is already active")
            }
            Self::RetiredCase(case_id) => {
                write!(
                    formatter,
                    "case '{case_id}' is no longer accepting background tasks"
                )
            }
            Self::RetiredDataSource {
                case_id,
                data_source_id,
            } => write!(
                formatter,
                "data source '{data_source_id}' in case '{case_id}' is no longer accepting background tasks"
            ),
            Self::Spawn(error) => write!(formatter, "failed to spawn background task: {error}"),
            Self::HeavyQueueClosed(task_id) => {
                write!(
                    formatter,
                    "heavy background task '{task_id}' could not be queued"
                )
            }
        }
    }
}

impl std::error::Error for TaskRegistrationError {}

#[derive(Default)]
pub(super) struct RegistryState {
    pub(super) updating: bool,
    pub(super) tasks: HashMap<String, TaskEntry>,
    pub(super) pending_cancellation: HashMap<String, Vec<Weak<ScopeRegistration>>>,
    pub(super) completed: HashMap<String, TaskResult>,
    pub(super) completed_order: VecDeque<String>,
    pub(super) retired_cases: HashSet<String>,
    pub(super) retired_sources: HashSet<(String, String)>,
}

#[derive(Default)]
pub(super) struct TaskRegistry {
    pub(super) state: Mutex<RegistryState>,
    pub(super) changed: Condvar,
}

impl TaskRegistry {
    pub(super) fn register(
        &self,
        task_id: &str,
        scope: Option<&TaskScope>,
        cancel: &Arc<AtomicBool>,
    ) -> Result<(), TaskRegistrationError> {
        let mut state = self.state.lock().expect("task registry lock poisoned");
        validate_registration(&state, task_id, scope)?;
        state.completed.remove(task_id);
        state
            .completed_order
            .retain(|candidate| candidate != task_id);
        let registration = Arc::new(());
        if let Some(pending) = state.pending_cancellation.remove(task_id) {
            for scope in pending.into_iter().filter_map(|scope| scope.upgrade()) {
                scope.bind(&registration);
            }
        }
        state.tasks.insert(
            task_id.to_owned(),
            TaskEntry {
                cancel_token: Arc::clone(cancel),
                scope: scope.cloned(),
                registration,
                cancellation: None,
            },
        );
        Ok(())
    }

    pub(super) fn complete(&self, task_id: String, result: TaskResult) {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.tasks.remove(&task_id);
        if state.completed.insert(task_id.clone(), result).is_none() {
            state.completed_order.push_back(task_id);
        }
        while state.completed.len() > MAX_COMPLETED_RESULTS {
            let Some(oldest) = state.completed_order.pop_front() else {
                break;
            };
            state.completed.remove(&oldest);
            tracing::warn!(
                task_id = oldest,
                "Evicted an unobserved background task result from the bounded registry"
            );
        }
        self.changed.notify_all();
    }
}

pub(super) fn validate_registration(
    state: &RegistryState,
    task_id: &str,
    scope: Option<&TaskScope>,
) -> Result<(), TaskRegistrationError> {
    if state.updating {
        return Err(TaskRegistrationError::UpdateInProgress);
    }
    if state.tasks.contains_key(task_id) {
        return Err(TaskRegistrationError::DuplicateTaskId(task_id.to_string()));
    }
    let Some(scope) = scope else {
        return Ok(());
    };
    if state.retired_cases.contains(&scope.case_id) {
        return Err(TaskRegistrationError::RetiredCase(scope.case_id.clone()));
    }
    for data_source_id in &scope.sources {
        if state
            .retired_sources
            .contains(&(scope.case_id.clone(), data_source_id.clone()))
        {
            return Err(TaskRegistrationError::RetiredDataSource {
                case_id: scope.case_id.clone(),
                data_source_id: data_source_id.clone(),
            });
        }
    }
    Ok(())
}

pub(super) fn cancel_and_collect(
    tasks: &HashMap<String, TaskEntry>,
    predicate: impl Fn(&TaskScope) -> bool,
) -> Vec<String> {
    tasks
        .iter()
        .filter_map(|(task_id, entry)| {
            let matches = entry.scope.as_ref().is_some_and(&predicate);
            if matches {
                entry.cancel();
            }
            matches.then_some(task_id.clone())
        })
        .collect()
}

pub(super) fn thread_name(task_id: &str) -> String {
    let bounded = task_id.chars().take(40).collect::<String>();
    format!("meow-task-{bounded}")
}
