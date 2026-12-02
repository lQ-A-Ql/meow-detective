use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{Receiver, SyncSender},
    Arc, Mutex,
};

use structure_runtime::structure_runtime::{
    registered_registry, ActivityDefinition, ActivityOutput, BindingContext, BindingDecision,
    ExecutableDescriptor, ExecutableRegistry, ExecutionContext, RuntimeError, StructureOperation,
};

pub struct NativeGate {
    pub target_id: String,
    pub started: SyncSender<()>,
    pub resume: Mutex<Receiver<()>>,
    used: AtomicBool,
}

impl NativeGate {
    pub fn new(target_id: String, started: SyncSender<()>, resume: Receiver<()>) -> Self {
        Self {
            target_id,
            started,
            resume: Mutex::new(resume),
            used: AtomicBool::new(false),
        }
    }
}

pub type Executed = Arc<Mutex<Vec<(String, String, String)>>>;

pub fn registry(gate: Option<Arc<NativeGate>>, executed: Executed) -> ExecutableRegistry {
    let native = Arc::new(registered_registry().unwrap());
    let mut registry = ExecutableRegistry::new(8).unwrap();
    for descriptor in native.descriptors() {
        registry
            .register(Box::new(ObservedOperation {
                native: native.clone(),
                descriptor,
                gate: gate.clone(),
                executed: executed.clone(),
            }))
            .unwrap();
    }
    registry
}

struct ObservedOperation {
    native: Arc<ExecutableRegistry>,
    descriptor: ExecutableDescriptor,
    gate: Option<Arc<NativeGate>>,
    executed: Executed,
}

impl ObservedOperation {
    fn operation(&self) -> &dyn StructureOperation {
        self.native
            .get(&self.descriptor.adapter_id, &self.descriptor.operation_id)
            .unwrap()
    }
}

impl StructureOperation for ObservedOperation {
    fn descriptor(&self) -> ExecutableDescriptor {
        self.descriptor.clone()
    }

    fn bind(&self, context: &BindingContext<'_>) -> Result<BindingDecision, RuntimeError> {
        self.operation().bind(context)
    }

    fn execute(
        &self,
        definition: &ActivityDefinition,
        context: &ExecutionContext<'_>,
    ) -> Result<ActivityOutput, RuntimeError> {
        let output = self.operation().execute(definition, context)?;
        output.proof.validate()?;
        self.executed.lock().unwrap().push((
            context.owner.attempt_id.clone(),
            definition.subject.identity().unwrap(),
            definition.work.operation_id.clone(),
        ));
        if let Some(gate) = &self.gate {
            if self.descriptor.operation_id == "verify-captured-range"
                && definition.subject.identity().unwrap() == gate.target_id
                && !gate.used.swap(true, Ordering::AcqRel)
            {
                gate.started.send(()).unwrap();
                gate.resume
                    .lock()
                    .unwrap()
                    .recv_timeout(std::time::Duration::from_secs(10))
                    .unwrap();
                // The read and its proof are native. Synchronization only delays their delivery.
                output.proof.validate()?;
            }
        }
        Ok(output)
    }

    fn restore(
        &self,
        definition: &ActivityDefinition,
        output: &ActivityOutput,
        context: &ExecutionContext<'_>,
    ) -> Result<(), RuntimeError> {
        self.operation().restore(definition, output, context)
    }
}
