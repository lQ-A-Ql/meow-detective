//! Application-wide settings and logging, independent of an open case.

pub use crate::settings_service::{
    active_resource_policy, load as load_app_settings, save as save_app_settings,
    AppResourceRuntime, AppSettings, ProcessResourcePolicy, ResourceProfile, SettingsError,
};

pub use crate::application_log_service::{
    ApplicationLogError, ApplicationLogPage, ApplicationLogRequest, ApplicationLogService,
    ApplicationLogSnapshot,
};
