use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use transport::CommandError;

const APP_CODE_NAME: &str = "Meow_Detective";
const RECENT_CASES_FILE: &str = "Meow_Detective-recent-cases.json";
use infrastructure::constants::MAX_RECENT_CASES;

/// Serialize standalone edits with the create, open and delete paths that
/// already own the case transition. Keep ownership if the caller disconnects.
pub(crate) async fn run<T: Send + 'static>(
    state: crate::state::AppState,
    operation: impl FnOnce() -> Result<T, CommandError> + Send + 'static,
) -> Result<T, CommandError> {
    let owner = state.case_transition_owner.clone().lock_owned().await;
    tauri::async_runtime::spawn_blocking(move || {
        let _owner = owner;
        operation()
    })
    .await
    .map_err(CommandError::from_join_error)?
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RecentCase {
    pub case_root: String,
    pub name: String,
    pub opened_at: String,
}

pub(crate) fn read_recent_cases() -> Result<Vec<RecentCase>, CommandError> {
    let path = recent_cases_path()?;
    let content = match std::fs::read_to_string(&path) {
        Ok(content) => content,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            tracing::error!(%error, "Failed to read recent cases");
            return Err(CommandError::internal("Failed to read recent cases"));
        }
    };
    let parsed: Vec<RecentCase> = serde_json::from_str(&content).map_err(|error| {
        tracing::error!(%error, "Failed to parse recent cases");
        CommandError::internal("Failed to read recent cases")
    })?;
    Ok(parsed
        .into_iter()
        .filter(|item| valid_recent_case_root(&item.case_root))
        .take(MAX_RECENT_CASES)
        .collect())
}

pub(crate) fn save_recent_cases(recent: &[RecentCase]) -> Result<(), CommandError> {
    let path = recent_cases_path()?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| {
            tracing::error!(%error, "Failed to create recent cases directory");
            CommandError::internal("Failed to save recent cases")
        })?;
    }
    let json = serde_json::to_string_pretty(recent).map_err(|error| {
        tracing::error!(%error, "Failed to serialize recent cases");
        CommandError::internal("Failed to save recent cases")
    })?;
    std::fs::write(&path, json).map_err(|error| {
        tracing::error!(%error, "Failed to write recent cases");
        CommandError::internal("Failed to save recent cases")
    })?;
    infrastructure::windows_platform::restrict_file_to_current_user(&path).map_err(|error| {
        tracing::error!(%error, "Failed to restrict recent cases file ACL");
        CommandError::security("Failed to secure recent cases file")
    })
}

pub(crate) fn recent_cases_path() -> Result<PathBuf, CommandError> {
    let base = std::env::var_os("FORENSICS_RECENT_CASES_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("APPDATA").map(PathBuf::from))
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))
        .ok_or_else(|| CommandError::internal("Cannot resolve APPDATA for recent cases"))?;
    Ok(base.join(APP_CODE_NAME).join(RECENT_CASES_FILE))
}

fn valid_recent_case_root(case_root: &str) -> bool {
    if case_root.trim().is_empty() || case_root.contains('\0') {
        return false;
    }
    let root = PathBuf::from(case_root);
    root.is_dir() && root.join("case.json").is_file() && root.join("app.db").is_file()
}

pub(crate) fn remember_recent_case(
    case_root: &Path,
    meta: &domain::CaseMeta,
) -> Result<(), CommandError> {
    let mut recent = read_recent_cases()?;
    recent.retain(|item| !super::transition::same_path(Path::new(&item.case_root), case_root));
    recent.insert(
        0,
        RecentCase {
            case_root: case_root.display().to_string(),
            name: meta.name.clone(),
            opened_at: chrono::Utc::now().to_rfc3339(),
        },
    );
    recent.truncate(MAX_RECENT_CASES);
    save_recent_cases(&recent)
}
