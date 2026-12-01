use evidence_emulation::{VmOptions, VmdkAdapter, VmwareFirmware, VmxConfig};

#[test]
fn vmx_uses_one_explicit_controller_for_all_members_and_skips_scsi_target_seven() {
    let additional = (1..15)
        .map(|index| format!("media-{index}/disk.vmdk"))
        .collect::<Vec<_>>();
    let config = VmxConfig::new("media-0/disk.vmdk", VmwareFirmware::Efi)
        .unwrap()
        .with_disk_adapter(VmdkAdapter::LsiLogic)
        .with_additional_disks(&additional)
        .unwrap();
    let text = config.render();
    VmxConfig::validate_rendered(&text, VmOptions::default(), false).unwrap();
    assert!(text.contains("scsi0:15.fileName"));
    assert!(!text.contains("scsi0:7."));
    assert!(!text.contains("ide0:"));
    assert!(VmxConfig::validate_rendered(
        &text.replace("scsi0:8.present = \"TRUE\"", "scsi0:8.present = \"FALSE\""),
        VmOptions::default(),
        false
    )
    .is_err());
}

#[test]
fn controller_capacity_and_duplicate_media_are_rejected_before_rendering() {
    let config = VmxConfig::new("disk.vmdk", VmwareFirmware::Bios).unwrap();
    assert!(config
        .clone()
        .with_additional_disks(&["DISK.vmdk".into()])
        .is_err());
    assert!(config
        .clone()
        .with_additional_disks(&["a.vmdk".into(), "b.vmdk".into()])
        .is_err());
    assert!(config
        .clone()
        .with_additional_disks(&["../disk.vmdk".into()])
        .is_err());
    let text = config
        .with_additional_disks(&["other.vmdk".into()])
        .unwrap()
        .render();
    VmxConfig::validate_rendered(&text, VmOptions::default(), false).unwrap();
}
