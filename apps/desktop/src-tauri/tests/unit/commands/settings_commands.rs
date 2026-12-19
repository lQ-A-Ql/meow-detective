use super::*;

#[test]
fn load_app_settings_returns_default_when_file_is_missing() {
    let temp = tempfile::tempdir().unwrap();
    let settings =
        app_services::cases::load_app_settings(&temp.path().join("missing.json")).unwrap();

    settings.validate().unwrap();
    assert_eq!(
        settings.import_analysis_mode,
        ImportAnalysisMode::MetadataOnly
    );
    let bytes = get_response(Ok(settings));
    let response = wire::GetSettingsResponse::decode(bytes.as_slice()).unwrap();
    let Some(wire::get_settings_response::Result::Value(settings)) = response.result else {
        panic!("initial settings must return a typed value");
    };
    assert_eq!(
        settings.import_analysis_mode,
        wire::ImportAnalysisMode::MetadataOnly as i32
    );
}

#[test]
fn persisted_app_settings_roundtrip() {
    let temp = tempfile::tempdir().unwrap();
    let case_root = temp.path().join("cases");
    let search_root = temp.path().join("images");
    std::fs::create_dir_all(&case_root).unwrap();
    std::fs::create_dir_all(&search_root).unwrap();
    let path = temp.path().join("settings.json");
    let settings = AppSettings {
        case_root: case_root.display().to_string(),
        image_search_paths: vec![search_root.display().to_string()],
        dev_event_trace: true,
        max_import_workers: Some(4),
        max_analysis_workers: Some(2),
        resource_profile: ResourceProfile::Standard,
        import_analysis_mode: ImportAnalysisMode::BudgetedContent,
        hex_chunk_bytes: 32 * 1024,
        max_viewer_range_length: 512 * 1024,
        max_inline_image_preview_bytes: 1024 * 1024,
        max_inline_media_preview_bytes: 10 * 1024 * 1024,
    };

    let bytes = get_response(Ok(settings.clone()));
    let response = wire::GetSettingsResponse::decode(bytes.as_slice()).unwrap();
    let Some(wire::get_settings_response::Result::Value(value)) = response.result else {
        panic!("settings must return a value");
    };
    let decoded = save_request(wire::SaveSettingsRequest {
        settings: Some(value),
    })
    .unwrap();
    app_services::cases::save_app_settings(&path, decoded).unwrap();
    let loaded = app_services::cases::load_app_settings(&path).unwrap();

    assert_eq!(loaded.case_root, settings.case_root);
    assert_eq!(loaded.image_search_paths, settings.image_search_paths);
    assert!(loaded.dev_event_trace);
    assert_eq!(loaded.max_import_workers, Some(4));
    assert_eq!(loaded.max_analysis_workers, Some(2));
    assert_eq!(
        loaded.import_analysis_mode,
        ImportAnalysisMode::BudgetedContent
    );
}

#[test]
fn wire_profile_defaults_and_requested_active_fields_are_not_conflated() {
    assert_eq!(requested_profile(0).unwrap(), ResourceProfile::Standard);
    assert_eq!(requested_profile(1).unwrap(), ResourceProfile::Standard);
    assert_eq!(requested_profile(2).unwrap(), ResourceProfile::Workstation);
    assert!(requested_profile(99).is_err());
    let root = tempfile::tempdir().unwrap();
    let mut requested = AppSettings::defaults(root.path()).unwrap();
    requested.resource_profile = ResourceProfile::Workstation;
    let value = settings(requested);
    assert_eq!(
        value.resource_profile,
        wire::ResourceProfile::Workstation as i32
    );
    assert_eq!(
        value.active_resource_policy.map(|value| value.profile),
        active_resource_policy().map(|value| profile(value.profile))
    );
}

#[test]
fn a_response_only_active_policy_does_not_override_the_next_start_request() {
    let root = tempfile::tempdir().unwrap();
    let requested = AppSettings::defaults(root.path()).unwrap();
    let mut value = settings(requested);
    value.active_resource_policy = Some(wire::ActiveResourcePolicy {
        profile: wire::ResourceProfile::Workstation as i32,
        root_bytes: 1,
        resident_target_bytes: 1,
    });
    let saved = save_request(wire::SaveSettingsRequest {
        settings: Some(value),
    })
    .unwrap();
    assert_eq!(saved.resource_profile, ResourceProfile::Standard);
}
