#[test]
fn unix_paths_preserve_literal_backslashes_in_systemd_unit_names() {
    let path = r"/usr/lib/systemd/system/run-vmblock\x2dfuse.mount";
    assert_eq!(
        evidence_core::filesystem::unix_path_components(path),
        [
            "usr",
            "lib",
            "systemd",
            "system",
            r"run-vmblock\x2dfuse.mount"
        ]
    );
    assert_eq!(
        evidence_core::filesystem::unix_path_components("/var//log/"),
        ["var", "log"]
    );
}
