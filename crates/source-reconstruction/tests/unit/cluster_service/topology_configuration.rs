use super::{machine, Configuration};
use domain::investigation::StorageReference;

#[test]
fn vm_drive_references_keep_only_named_volumes_and_require_their_store_fsid() {
    let bytes = b"name: database\nscsi0: rbd-a:vm-300-disk-1,cache=none\n\
        ide2: local:iso/installer.iso\nscsi1: /dev/sdb\nsata0: other:vm-300-disk-2\n\
        [snapshot]\nscsi0: rbd-a:vm-300-disk-0\n";
    let vm = machine(bytes).unwrap();
    assert_eq!(vm.drives.len(), 2);
    assert_eq!(vm.drives["scsi0"], "rbd-a:vm-300-disk-1");
    let mut config = Configuration::default();
    let fsid = "0c567506-6236-4826-801e-72aef59a9619";
    config.ceph_stores.insert("rbd-a".into(), fsid.into());
    assert_eq!(config.storage_reference(&vm.drives["sata0"]), None);
    assert_eq!(
        config.storage_reference(&vm.drives["scsi0"]),
        Some(StorageReference::Rbd {
            fsid: fsid.into(),
            pool: None,
            image: "vm-300-disk-1".into(),
        })
    );
}
