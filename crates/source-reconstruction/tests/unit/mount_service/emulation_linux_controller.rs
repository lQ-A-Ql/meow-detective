use std::io::Write;

use super::*;

fn cpio_archive(names: &[&str]) -> Vec<u8> {
    let mut archive = Vec::new();
    for name in names {
        archive = cpio::newc::Builder::new(name)
            .mode(0o100644)
            .write(archive, 0)
            .finish()
            .unwrap();
    }
    cpio::newc::trailer(archive).unwrap()
}

fn evidence_from_archive(archive: &[u8]) -> LinuxControllerEvidence {
    let (ide, lsi) = inspect_initramfs_driver_names(archive).unwrap();
    LinuxControllerEvidence { ide, lsi }
}

fn gzip(payload: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(payload).unwrap();
    encoder.finish().unwrap()
}

#[test]
fn selects_controllers_only_from_supported_module_names() {
    let ide = evidence_from_archive(&cpio_archive(&["kernel/ata_piix.ko.xz"]));
    assert_eq!(ide.decision().unwrap().adapter, VmdkAdapter::Ide);
    let lsi = evidence_from_archive(&cpio_archive(&["kernel/mptspi.ko.zst"]));
    assert_eq!(lsi.decision().unwrap().adapter, VmdkAdapter::LsiLogic);
    let both = evidence_from_archive(&cpio_archive(&["kernel/ata_piix.ko", "kernel/mptspi.ko"]));
    assert_eq!(both.decision().unwrap().adapter, VmdkAdapter::Ide);
    assert_eq!(
        both.decision_for_media(3).unwrap().adapter,
        VmdkAdapter::LsiLogic
    );
    for module in [
        "vmw_pvscsi.ko",
        "mptbase.ko",
        "ata_piix.ko.disabled",
        "mptspi.ko.backup",
        "ATA_PIIX.KO.XZ",
    ] {
        assert!(evidence_from_archive(&cpio_archive(&[module]))
            .decision()
            .is_err());
    }
    assert!(LinuxControllerEvidence::default().decision().is_err());
}

#[test]
fn decodes_supported_compressions_and_concatenated_microcode_archives() {
    let archive = cpio_archive(&["kernel/mptspi.ko"]);
    let mut xz = xz2::write::XzEncoder::new(Vec::new(), 6);
    xz.write_all(&archive).unwrap();
    let mut lz4 = lz4_flex::frame::FrameEncoder::new(Vec::new());
    lz4.write_all(&archive).unwrap();
    for compressed in [
        gzip(&archive),
        xz.finish().unwrap(),
        zstd::stream::encode_all(std::io::Cursor::new(&archive), 1).unwrap(),
        lz4.finish().unwrap(),
    ] {
        assert!(inspect_initramfs_driver_names(&compressed).unwrap().1);
        let mut combined = cpio_archive(&["kernel/x86/microcode/GenuineIntel.bin"]);
        combined.extend([0; 16]);
        combined.extend(compressed);
        assert!(inspect_initramfs_driver_names(&combined).unwrap().1);
    }
}

#[test]
fn rejects_truncated_corrupt_and_unsupported_segments() {
    assert!(inspect_initramfs_driver_names(b"unknown-format").is_err());
    let mut archive = cpio_archive(&["kernel/ata_piix.ko"]);
    archive.truncate(archive.len() - cpio_archive(&[]).len());
    assert!(inspect_initramfs_driver_names(&archive).is_err());
    let mut truncated = cpio_archive(&["kernel/ata_piix.ko"]);
    truncated.pop();
    assert!(inspect_initramfs_driver_names(&truncated).is_err());
    let mut corrupt_tail = cpio_archive(&["kernel/ata_piix.ko"]);
    corrupt_tail.extend(b"070701ZZZZ");
    corrupt_tail.extend(cpio_archive(&["kernel/mptspi.ko"]));
    assert!(inspect_initramfs_driver_names(&corrupt_tail).is_err());
    let mut corrupt_compression = cpio_archive(&["kernel/ata_piix.ko"]);
    corrupt_compression.extend([0x1f, 0x8b, 0x08, 0x00, 0xde, 0xad, 0xbe, 0xef]);
    assert!(inspect_initramfs_driver_names(&corrupt_compression).is_err());
}

#[test]
fn validates_crc_payload_and_compression_depth() {
    for checksum in [120, 0] {
        let mut entry = cpio::newc::Builder::new("kernel/ata_piix.ko")
            .mode(0o100644)
            .write_crc(Vec::new(), 1, checksum);
        entry.write_all(b"x").unwrap();
        let archive = cpio::newc::trailer(entry.finish().unwrap()).unwrap();
        assert_eq!(
            inspect_initramfs_driver_names(&archive).is_ok(),
            checksum == 120
        );
    }
    let mut archive = cpio_archive(&["kernel/mptspi.ko"]);
    for _ in 0..4 {
        archive = gzip(&archive)
    }
    assert!(inspect_initramfs_driver_names(&archive).unwrap().1);
    assert!(inspect_initramfs_driver_names(&gzip(&archive)).is_err());
}

#[test]
fn filesystem_probe_preserves_read_errors_and_builtin_driver_evidence() {
    let directory = tempfile::tempdir().unwrap();
    let boot = directory.path().join("boot");
    std::fs::create_dir_all(&boot).unwrap();
    let fs = evidence_core::LogicalFsReader::open(directory.path(), "root").unwrap();
    assert!(inspect_initramfs(&fs, "boot/initrd.img-6.1").is_err());
    std::fs::write(boot.join("initrd.img-6.1"), cpio_archive(&[])).unwrap();
    let modules = directory.path().join("lib/modules/6.1");
    std::fs::create_dir_all(&modules).unwrap();
    std::fs::write(modules.join("modules.builtin"), b"kernel/ata_piix.ko\n").unwrap();
    assert_eq!(
        inspect_initramfs(&fs, "boot/initrd.img-6.1")
            .unwrap()
            .decision()
            .unwrap()
            .adapter,
        VmdkAdapter::Ide
    );
    std::fs::write(directory.path().join("inaccessible"), b"ordinary file").unwrap();
    assert!(inspect_initramfs(&fs, "inaccessible/boot").is_err());
}
