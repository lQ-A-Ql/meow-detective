use super::*;

fn resolved_unit(path: &str) -> std::collections::BTreeMap<String, Value> {
    let catalog = artifacts_linux::SystemdUnitCatalog::new([artifacts_linux::SystemdUnitFile {
        path: path.into(),
        is_symlink: false,
    }])
    .unwrap();
    let content =
        b"[Unit]\nDescription=Kubernetes kubelet\n[Service]\nExecStart=/usr/bin/kubelet\n";
    let unit = catalog
        .resolve("kubelet.service", |_, _| Ok(content.to_vec()))
        .unwrap();
    std::collections::BTreeMap::from([
        ("configKind".into(), "systemdServiceUnit".into()),
        ("sourcePath".into(), path.into()),
        ("name".into(), unit.name.into()),
        ("unitFile".into(), unit.unit_file.into()),
        ("state".into(), unit.state.into()),
    ])
}

#[test]
fn resolved_vendor_service_is_included_in_host_facts() {
    let mut facts = LinuxEvidenceFacts::default();
    project(
        &resolved_unit("/usr/lib/systemd/system/kubelet.service"),
        &mut facts,
    );
    assert_eq!(facts.services, ["kubelet"]);
}

#[test]
fn diagnostic_units_and_container_units_do_not_become_host_services() {
    for key in ["diagnostic", "overlayContext"] {
        let mut attrs = resolved_unit("/usr/lib/systemd/system/kubelet.service");
        attrs.insert(key.into(), "unavailable".into());
        let mut facts = LinuxEvidenceFacts::default();
        project(&attrs, &mut facts);
        assert!(facts.services.is_empty());
    }
}

#[test]
fn a_unit_path_without_a_resolved_unit_is_not_service_evidence() {
    let mut attrs = resolved_unit("/etc/systemd/system/kubelet.service");
    attrs.remove("unitFile");
    let mut facts = LinuxEvidenceFacts::default();
    project(&attrs, &mut facts);
    assert!(facts.services.is_empty());
}
