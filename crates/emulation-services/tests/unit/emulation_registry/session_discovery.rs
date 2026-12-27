use std::path::Path;

use super::find_active_session_with;

use crate::tests::emulation_registered_source as registered_source;

#[test]
fn only_running_workspace_for_requested_source_is_selected() {
    let source = registered_source::RegisteredSource::new(&vec![0x42; 4096]);
    let resources = source.resources(false);
    let binding = resources.binding();
    assert_eq!(binding.capture().source, source.reference);
    let root = &source.active.case_root;
    let active = write_workspace(root, "11111111-1111-4111-8111-111111111111", &binding);
    let other = write_workspace(root, "22222222-2222-4222-8222-222222222222", &binding);
    let other_source = registered_source::RegisteredSource::new(&vec![0x24; 4096]);
    let other_resources = other_source.resources(false);
    let unrelated = write_workspace(
        root,
        "33333333-3333-4333-8333-333333333333",
        &other_resources.binding(),
    );

    let active_vmx = active.join("machine.vmx");
    let result = find_active_session_with(
        root,
        &source.active.meta.id.0,
        &source.source.id.0,
        |path| Ok(path == active_vmx.as_path()),
    )
    .expect("discovery should succeed");

    assert_eq!(
        result.as_deref(),
        Some("emulation-11111111-1111-4111-8111-111111111111")
    );
    assert_ne!(other, unrelated);
}

#[test]
fn malformed_or_stale_provenance_is_ignored() {
    let source = registered_source::RegisteredSource::new(&vec![0x42; 4096]);
    let root = &source.active.case_root;
    let stale = root.join("emulation").join("stale");
    std::fs::create_dir_all(&stale).expect("stale workspace");
    std::fs::write(stale.join("provenance.json"), b"not-json").expect("provenance");
    std::fs::write(stale.join("machine.vmx"), b"config.version = \"8\"").expect("vmx");

    let result = find_active_session_with(
        root,
        &source.active.meta.id.0,
        &source.source.id.0,
        |_path| Ok(true),
    )
    .expect("discovery should succeed");
    assert!(result.is_none());
}

fn write_workspace(
    root: &Path,
    uuid: &str,
    binding: &domain::structure::SourceBinding,
) -> std::path::PathBuf {
    let directory = root.join("emulation").join(uuid);
    std::fs::create_dir_all(&directory).expect("workspace");
    std::fs::write(
        directory.join("provenance.json"),
        serde_json::to_vec(&serde_json::json!({
            "sessionId": format!("emulation-{uuid}"),
            "caseId": binding.capture().source.case_id,
            "dataSourceId": binding.capture().source.source_id,
            "sourceBinding": binding,
        }))
        .unwrap(),
    )
    .expect("provenance");
    std::fs::write(directory.join("machine.vmx"), b"config.version = \"8\"").expect("vmx");
    directory
}
