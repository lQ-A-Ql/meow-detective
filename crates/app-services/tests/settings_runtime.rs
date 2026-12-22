use app_services::{
    active_resource_policy, AppResourceRuntime, AppSettings, ResourceProfile, SettingsError,
};

#[test]
fn requested_profile_is_loaded_before_activation_and_cannot_switch_a_live_process() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("app-settings.json");
    assert!(active_resource_policy().is_none());
    let defaults = AppSettings::defaults(root.path()).unwrap();
    let mut legacy = serde_json::to_value(&defaults).unwrap();
    legacy.as_object_mut().unwrap().remove("resourceProfile");
    std::fs::write(&path, serde_json::to_vec(&legacy).unwrap()).unwrap();
    let loaded = app_services::load_app_settings(&path).unwrap();
    assert_eq!(loaded.resource_profile, defaults.resource_profile);
    let mut loaded = loaded;
    loaded.resource_profile = ResourceProfile::Standard;
    let removable = tempfile::tempdir().unwrap();
    loaded.image_search_paths = vec![removable.path().to_str().unwrap().to_owned()];
    app_services::save_app_settings(&path, loaded.clone()).unwrap();
    removable.close().unwrap();
    assert!(loaded.validate().is_err());
    assert_eq!(app_services::load_app_settings(&path).unwrap(), loaded);
    assert!(active_resource_policy().is_none());
    let runtime = AppResourceRuntime::start(&path).unwrap();
    let active = active_resource_policy().unwrap();
    assert_eq!(active.profile, ResourceProfile::Standard);
    assert_eq!(active.root_bytes, 1536 * 1024 * 1024);
    let mut requested = defaults;
    requested.resource_profile = ResourceProfile::Workstation;
    std::fs::write(&path, serde_json::to_vec(&requested).unwrap()).unwrap();
    assert_eq!(
        app_services::load_app_settings(&path)
            .unwrap()
            .resource_profile,
        ResourceProfile::Workstation
    );
    assert!(matches!(
        AppResourceRuntime::start(&path),
        Err(SettingsError::Profile(_))
    ));
    assert_eq!(active_resource_policy().unwrap(), active);
    drop(runtime);
}

#[test]
fn unsupported_explicit_profile_name_never_silently_selects_standard() {
    let root = tempfile::tempdir().unwrap();
    let mut value = serde_json::to_value(AppSettings::defaults(root.path()).unwrap()).unwrap();
    value["resourceProfile"] = serde_json::json!("future-mode");
    assert!(serde_json::from_value::<AppSettings>(value).is_err());
}
