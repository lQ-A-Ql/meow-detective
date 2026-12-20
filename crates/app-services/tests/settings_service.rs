use app_services::cases::{load_app_settings, save_app_settings, AppSettings, SettingsError};
use import_core::processing::ImportAnalysisMode;

fn workspace() -> tempfile::TempDir {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.codex-tmp/settings-service-tests");
    std::fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

#[test]
fn settings_initialize_their_case_directory_and_atomically_replace_the_configuration() {
    let workspace = workspace();
    let path = workspace.path().join("settings/app-settings.json");
    let mut settings = load_app_settings(&path).unwrap();
    assert_eq!(
        settings.import_analysis_mode,
        ImportAnalysisMode::MetadataOnly
    );
    assert!(std::path::Path::new(&settings.case_root).is_dir());
    settings.max_import_workers = Some(4);
    settings.import_analysis_mode = ImportAnalysisMode::FullContent;
    let saved = save_app_settings(&path, settings.clone()).unwrap();
    assert_eq!(load_app_settings(&path).unwrap(), saved);
    save_app_settings(&path, settings.clone()).unwrap();
    assert_eq!(load_app_settings(&path).unwrap(), settings);
    assert_eq!(
        std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
        2
    );
}

#[test]
fn removing_the_retired_debug_preference_preserves_other_settings_and_strict_validation() {
    let workspace = workspace();
    let path = workspace.path().join("app-settings.json");
    let settings = AppSettings::defaults(workspace.path()).unwrap();
    let mut persisted = serde_json::to_value(&settings).unwrap();
    persisted["devEventTrace"] = serde_json::json!(true);
    std::fs::write(&path, serde_json::to_vec(&persisted).unwrap()).unwrap();
    let loaded = load_app_settings(&path).unwrap();
    assert_eq!(loaded, settings);

    save_app_settings(&path, loaded).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert!(saved.get("devEventTrace").is_none());
    persisted["unexpectedSetting"] = serde_json::json!(true);
    std::fs::write(&path, serde_json::to_vec(&persisted).unwrap()).unwrap();
    assert!(matches!(
        load_app_settings(&path),
        Err(SettingsError::Json(_))
    ));
}

#[test]
fn invalid_settings_do_not_replace_an_existing_configuration() {
    let workspace = workspace();
    let path = workspace.path().join("app-settings.json");
    let mut settings = load_app_settings(&path).unwrap();
    save_app_settings(&path, settings.clone()).unwrap();
    let original = std::fs::read(&path).unwrap();
    settings.case_root = workspace.path().join("missing").display().to_string();
    assert!(save_app_settings(&path, settings).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), original);
    for workers in [true, false] {
        let mut settings = load_app_settings(&path).unwrap();
        if workers {
            settings.max_import_workers = Some(0);
        } else {
            settings.max_analysis_workers = Some(0);
        }
        assert!(matches!(
            save_app_settings(&path, settings),
            Err(SettingsError::Invalid(_))
        ));
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }
}

#[test]
fn corrupt_or_incomplete_settings_return_errors_without_selecting_defaults() {
    let workspace = workspace();
    let path = workspace.path().join("app-settings.json");
    for bytes in [b"{".as_slice(), br#"{"caseRoot":"ignored"}"#.as_slice()] {
        std::fs::write(&path, bytes).unwrap();
        assert!(matches!(
            load_app_settings(&path),
            Err(SettingsError::Json(_))
        ));
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }
    let mut settings = AppSettings::defaults(workspace.path()).unwrap();
    settings.max_viewer_range_length = domain::evidence_io::MAX_FILE_RANGE_LENGTH + 1;
    assert!(matches!(
        settings.validate(),
        Err(SettingsError::Invalid(_))
    ));
    let mut value = serde_json::to_value(AppSettings::defaults(workspace.path()).unwrap()).unwrap();
    value["importAnalysisMode"] = serde_json::json!("unsupportedMode");
    std::fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
    assert!(matches!(
        load_app_settings(&path),
        Err(SettingsError::Json(_))
    ));
}
