use super::{
    media::SessionMedia,
    workspace::{ProvenanceIds, SessionWorkspace},
    EmulationRegistryError,
};
use emulation_services::emulation_plan::EmulationPlanError;
use emulation_services::emulation_plan::PreparedEmulationResources;
use evidence_emulation::{VmOptions, VmdkDescriptor, VmwareFirmware, VmxConfig};

pub(super) fn write_machine(
    workspace: &SessionWorkspace,
    media: &[SessionMedia],
    resources: &PreparedEmulationResources,
    guest: &super::guest::GuestProfile,
    options: VmOptions,
    ids: ProvenanceIds<'_>,
) -> Result<(), EmulationRegistryError> {
    let plan = resources
        .facts()
        .preflight
        .media_plan
        .as_ref()
        .ok_or_else(|| {
            EmulationPlanError::SourceNotReady("composed media plan is missing".into())
        })?;
    if media.len() != resources.media().len() || media.is_empty() {
        return Err(EmulationPlanError::SourceNotReady("composed media changed".into()).into());
    }
    let mut paths = Vec::new();
    for (index, (item, expected)) in media.iter().zip(resources.media()).enumerate() {
        if item.source_id != expected.source_id().0
            || item.identity != expected.parent().identity
            || item.disk.len() != expected.parent().identity.logical_length()
        {
            return Err(EmulationPlanError::SourceNotReady("composed media changed".into()).into());
        }
        let descriptor = VmdkDescriptor::new(&item.identity, "mount/disk.raw", guest.disk_adapter)?;
        if item.workspace.extent_length().map_err(workspace_error)? != item.disk.len() {
            return Err(
                EmulationPlanError::SourceNotReady("mounted media length changed".into()).into(),
            );
        }
        item.workspace
            .write_vmdk(&descriptor.render())
            .map_err(workspace_error)?;
        paths.push(format!("media-{index}/disk.vmdk"));
    }
    let firmware = match plan.firmware.as_str() {
        "efi" => VmwareFirmware::Efi,
        "bios" => VmwareFirmware::Bios,
        _ => return Err(EmulationPlanError::SourceNotReady("boot firmware changed".into()).into()),
    };
    let vmx = VmxConfig::new(&paths[0], firmware)?
        .with_guest_os(&guest.guest_os)?
        .with_disk_adapter(guest.disk_adapter)
        .with_additional_disks(&paths[1..])?
        .with_linux_network_interface_index(guest.network_pci_slot)
        .with_options(options)?;
    let rendered = vmx.render();
    VmxConfig::validate_rendered(&rendered, options, false)?;
    workspace.write_vmx(&rendered).map_err(workspace_error)?;
    workspace
        .write_media_provenance(ids, resources, options)
        .map_err(workspace_error)
}

fn workspace_error(error: super::workspace::WorkspaceError) -> EmulationRegistryError {
    EmulationRegistryError::Workspace(error.to_string())
}
