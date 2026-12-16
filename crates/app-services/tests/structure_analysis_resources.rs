use std::sync::Arc;

use app_services::import::StructureRunCapabilityPort;
use evidence_access::{
    bitlocker_runtime::BitLockerUnlockRegistry, file_service::PreviewRuntimeRegistry,
};
use structure_runtime::structure_runtime::register_selected_native_processing;
use structure_runtime::structure_runtime::AnalysisExecutionPort;
use structure_runtime::structure_runtime::ExecutableRegistry;
use structure_runtime::structure_runtime::NativeProcessingSelection;
use structure_runtime::structure_runtime::NativeProcessingSettings;

#[test]
fn plugin_operation_owns_the_configured_unlock_registry_until_release() {
    let unlocks = Arc::new(BitLockerUnlockRegistry::default());
    let capabilities = StructureRunCapabilityPort::with_bitlocker(
        Arc::new(PreviewRuntimeRegistry::default()),
        Arc::clone(&unlocks),
    );
    let mut registry = ExecutableRegistry::new(4).unwrap();
    register_selected_native_processing(
        &mut registry,
        vec![],
        NativeProcessingSettings {
            analysis_mode: Default::default(),
            max_workers: Some(1),
            projection_policy: Default::default(),
        },
        NativeProcessingSelection::Plugins,
        capabilities.analysis_runtime(),
        None,
    )
    .unwrap();
    assert_eq!(Arc::strong_count(&unlocks), 3);
    drop(capabilities);
    assert_eq!(Arc::strong_count(&unlocks), 2);
    drop(registry);
    assert_eq!(Arc::strong_count(&unlocks), 1);
}
