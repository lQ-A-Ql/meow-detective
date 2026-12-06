/// Resolved VM identity and storage-controller policy for one source.
pub(super) struct GuestProfile {
    pub(super) is_linux: bool,
    pub(super) guest_os: String,
    pub(super) disk_adapter: evidence_emulation::VmdkAdapter,
    pub(super) disk_adapter_reason: String,
    pub(super) network_pci_slot: u16,
}

/// Linux derives both the guestid and storage controller from read-only
/// evidence probes. Windows keeps the inbox IDE path and windows9-64 profile.
pub(super) fn guest_profile(
    linux: Option<source_reconstruction::mount_service::LinuxGuestProfile>,
) -> GuestProfile {
    if let Some(profile) = linux {
        GuestProfile {
            is_linux: true,
            guest_os: profile.guest_os,
            disk_adapter: profile.disk_adapter,
            disk_adapter_reason: profile.disk_adapter_reason,
            network_pci_slot: profile.network_pci_slot,
        }
    } else {
        GuestProfile {
            is_linux: false,
            guest_os: "windows9-64".to_string(),
            disk_adapter: evidence_emulation::VmdkAdapter::Ide,
            disk_adapter_reason: "Windows guest uses the inbox IDE controller".to_string(),
            network_pci_slot: 160,
        }
    }
}
