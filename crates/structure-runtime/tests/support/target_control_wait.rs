use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{Receiver, SyncSender},
    Arc, Mutex,
};

use source_kernel::resources::ResourcePool;
use structure_runtime::structure_runtime::{
    ActivityDefinition, ActivityOutput, BindingContext, BindingDecision, ExecutableDescriptor,
    ExecutableRegistry, ExecutionContext, RuntimeError, StructureOperation,
};

pub struct ReadPools {
    pub run: ResourcePool,
    pub activity: ResourcePool,
}

pub struct BeforeRead {
    pub target_id: String,
    pub pool: SyncSender<ReadPools>,
    pub start_read: Mutex<Receiver<()>>,
    used: AtomicBool,
}

impl BeforeRead {
    pub fn new(target_id: String, pool: SyncSender<ReadPools>, start_read: Receiver<()>) -> Self {
        Self {
            target_id,
            pool,
            start_read: Mutex::new(start_read),
            used: AtomicBool::new(false),
        }
    }
}

pub fn registry(native: ExecutableRegistry, gate: Arc<BeforeRead>) -> ExecutableRegistry {
    let native = Arc::new(native);
    let mut registry = ExecutableRegistry::new(16).unwrap();
    for descriptor in native.descriptors() {
        registry
            .register(Box::new(NativeOperation {
                native: native.clone(),
                gate: gate.clone(),
                descriptor,
            }))
            .unwrap();
    }
    registry
}

struct NativeOperation {
    native: Arc<ExecutableRegistry>,
    gate: Arc<BeforeRead>,
    descriptor: ExecutableDescriptor,
}

impl NativeOperation {
    fn native(&self) -> &dyn StructureOperation {
        self.native
            .get(&self.descriptor.adapter_id, &self.descriptor.operation_id)
            .unwrap()
    }
}

impl StructureOperation for NativeOperation {
    fn descriptor(&self) -> ExecutableDescriptor {
        self.descriptor.clone()
    }

    fn bind(&self, context: &BindingContext<'_>) -> Result<BindingDecision, RuntimeError> {
        self.native().bind(context)
    }

    fn execute(
        &self,
        definition: &ActivityDefinition,
        context: &ExecutionContext<'_>,
    ) -> Result<ActivityOutput, RuntimeError> {
        if definition.subject.identity().unwrap() == self.gate.target_id
            && !self.gate.used.swap(true, Ordering::AcqRel)
        {
            self.gate
                .pool
                .send(ReadPools {
                    run: context.resources.pool(),
                    activity: source_kernel::resources::current_pool(),
                })
                .unwrap();
            self.gate
                .start_read
                .lock()
                .unwrap()
                .recv_timeout(std::time::Duration::from_secs(10))
                .unwrap();
        }
        self.native().execute(definition, context)
    }

    fn restore(
        &self,
        definition: &ActivityDefinition,
        output: &ActivityOutput,
        context: &ExecutionContext<'_>,
    ) -> Result<(), RuntimeError> {
        self.native().restore(definition, output, context)
    }
}
