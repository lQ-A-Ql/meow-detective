use super::*;
use evidence_core::LogicalFsReader;

fn initramfs() -> Vec<u8> {
    let archive = cpio::newc::Builder::new("kernel/ata_piix.ko")
        .mode(0o100644)
        .write(Vec::new(), 0)
        .finish()
        .unwrap();
    cpio::newc::trailer(archive).unwrap()
}

#[test]
fn each_install_uses_only_its_configured_boot_volume() {
    let directory = tempfile::tempdir().unwrap();
    let first = directory.path().join("first");
    let second = directory.path().join("second");
    let boot = directory.path().join("boot");
    for root in [&first, &second] {
        std::fs::create_dir_all(root.join("etc")).unwrap();
    }
    std::fs::create_dir_all(&boot).unwrap();
    std::fs::write(
        first.join("etc/fstab"),
        "UUID=boot-a /boot ext4 defaults 0 2\n",
    )
    .unwrap();
    std::fs::write(
        second.join("etc/fstab"),
        "UUID=boot-b /boot ext4 defaults 0 2\n",
    )
    .unwrap();
    std::fs::write(boot.join("vmlinuz-6.1"), b"kernel").unwrap();
    std::fs::write(boot.join("initrd.img-6.1"), initramfs()).unwrap();
    let boot_fs = LogicalFsReader::open(&boot, "boot").unwrap();
    let volumes = vec![BootVolume {
        filesystem_uuid: Some("boot-a".into()),
        assets: inspect_assets(&boot_fs, "").unwrap(),
        ..Default::default()
    }];
    let inspect = |path: &std::path::Path| {
        let fs = LogicalFsReader::open(path, "root").unwrap();
        inspect_bound_boot(&fs, |spec| lookup_assets(&volumes, spec)).unwrap()
    };
    assert!(inspect(&first).pair);
    assert!(!inspect(&second).kernel);
    std::fs::create_dir_all(second.join("boot")).unwrap();
    std::fs::write(second.join("boot/vmlinuz-unrelated"), b"kernel").unwrap();
    assert!(!inspect(&second).kernel);
}

#[test]
fn local_boot_requires_exact_names_and_a_matching_initramfs_version() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(directory.path().join("boot")).unwrap();
    std::fs::write(directory.path().join("boot/VMLINUZ-6.1"), b"kernel").unwrap();
    let fs = LogicalFsReader::open(directory.path(), "root").unwrap();
    assert!(!inspect_bound_boot(&fs, |_| unreachable!()).unwrap().kernel);
    std::fs::write(directory.path().join("boot/vmlinuz-6.2"), b"kernel").unwrap();
    std::fs::write(directory.path().join("boot/initrd.img-5.1"), initramfs()).unwrap();
    let assets = inspect_bound_boot(&fs, |_| unreachable!()).unwrap();
    assert!(assets.kernel);
    assert!(!assets.pair);
    std::fs::write(directory.path().join("boot/initrd.img-6.2"), initramfs()).unwrap();
    assert!(inspect_bound_boot(&fs, |_| unreachable!()).unwrap().pair);
}

#[test]
fn invalid_or_ambiguous_boot_configuration_returns_an_error() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(directory.path().join("etc")).unwrap();
    std::fs::write(
        directory.path().join("etc/fstab"),
        "UUID=a /boot ext4 defaults 0 invalid\n",
    )
    .unwrap();
    let fs = LogicalFsReader::open(directory.path(), "root").unwrap();
    assert!(inspect_bound_boot(&fs, |_| unreachable!()).is_err());
    let volumes = [
        BootVolume {
            filesystem_uuid: Some("duplicated".into()),
            ..Default::default()
        },
        BootVolume {
            filesystem_uuid: Some("duplicated".into()),
            ..Default::default()
        },
    ];
    assert!(lookup_assets(&volumes, "UUID=duplicated").is_err());
}
