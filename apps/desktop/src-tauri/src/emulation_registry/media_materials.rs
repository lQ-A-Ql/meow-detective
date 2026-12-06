use super::{
    media::SessionMedia,
    workspace::{ProvenanceIds, SessionWorkspace},
    EmulationRegistryError,
};
use evidence_emulation::{VmOptions, VmdkDescriptor, VmwareFirmware, VmxConfig};
use source_reconstruction::mount_service::MountServiceError;
use transport::dto::EmulationMediaPlanDto;

pub(super) fn write_machine(
    workspace: &SessionWorkspace,
    media: &[SessionMedia],
    plan: &EmulationMediaPlanDto,
    guest: &super::guest::GuestProfile,
    options: VmOptions,
    ids: ProvenanceIds<'_>,
    dependencies: &[domain::structure::SourceRevisionRef],
) -> Result<(), EmulationRegistryError> {
    let mut paths = Vec::new();
    for (index, item) in media.iter().enumerate() {
        let descriptor = VmdkDescriptor::new(&item.identity, "mount/disk.raw", guest.disk_adapter)?;
        if item.workspace.extent_length().map_err(workspace_error)? != item.disk.len() {
            return Err(
                MountServiceError::SourceNotReady("mounted media length changed".into()).into(),
            );
        }
        item.workspace
            .write_vmdk(&descriptor.render())
            .map_err(workspace_error)?;
        paths.push(format!("media-{index}/disk.vmdk"));
    }
    let firmware = if plan.firmware == "efi" {
        VmwareFirmware::Efi
    } else {
        VmwareFirmware::Bios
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
        .write_media_provenance(
            ids,
            plan,
            &dependencies
                .iter()
                .map(|item| item.source_id.clone())
                .collect::<Vec<_>>(),
            options,
        )
        .map_err(workspace_error)
}

fn workspace_error(error: super::workspace::WorkspaceError) -> EmulationRegistryError {
    EmulationRegistryError::Workspace(error.to_string())
}
