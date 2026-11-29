#[test]
fn evidence_root_removal_preserves_unix_filename_escapes() {
    assert_eq!(
        infrastructure::paths::evidence_relative_unix_path(
            r"[P17]/usr/lib/systemd/system/run-vmblock\x2dfuse.mount"
        ),
        r"/usr/lib/systemd/system/run-vmblock\x2dfuse.mount"
    );
    assert_eq!(
        infrastructure::paths::evidence_relative_path(r"[P17]\Windows\System32"),
        "/Windows/System32"
    );
}
