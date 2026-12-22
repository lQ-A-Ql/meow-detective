use app_services::{active_resource_policy, AppResourceRuntime, AppSettings};
use source_kernel::resources::{host_memory_snapshot, MIB};

#[test]
fn desktop_start_uses_the_adaptive_policy_when_no_profile_was_saved() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("app-settings.json");
    let mut settings = serde_json::to_value(AppSettings::defaults(root.path()).unwrap()).unwrap();
    settings.as_object_mut().unwrap().remove("resourceProfile");
    std::fs::write(&path, serde_json::to_vec(&settings).unwrap()).unwrap();

    assert!(active_resource_policy().is_none());
    let _runtime = AppResourceRuntime::start(&path).unwrap();
    let active = active_resource_policy().unwrap();
    assert!((1536 * MIB..=8192 * MIB).contains(&active.root_bytes));
    assert_eq!(active.root_bytes % (256 * MIB), 0);
    if let Some(total) = host_memory_snapshot().total_physical_bytes {
        if cfg!(windows) && total >= 30 * 1024 * MIB {
            assert_eq!(active.profile, app_services::ResourceProfile::Workstation);
            let expected = ((total / 4) / (256 * MIB) * (256 * MIB)).clamp(6144 * MIB, 8192 * MIB);
            assert_eq!(active.root_bytes, expected);
        } else if total >= 12 * 1024 * MIB {
            assert!(active.root_bytes > 1536 * MIB);
        }
    }
    assert_eq!(active, source_kernel::resources::process_resource_policy());
    assert!(
        !serde_json::from_slice::<serde_json::Value>(&std::fs::read(&path).unwrap())
            .unwrap()
            .as_object()
            .unwrap()
            .contains_key("resourceProfile")
    );
}
