pub use emulation_services::emulation_registry::{
    BypassCaseRef, EmulationGuestPhase, EmulationRegistry, EmulationSessionStatus, EmulationState,
};

pub(crate) fn maintenance_tool_available() -> bool {
    emulation_services::emulation_registry::maintenance_tool_available(
        crate::embedded_maintenance::path,
    )
}
