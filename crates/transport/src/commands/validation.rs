pub(crate) fn validate_import_source_path(path: &str) -> Result<(), String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("sourcePath is required".to_string());
    }
    if trimmed.contains('\0') {
        return Err("sourcePath contains a null byte".to_string());
    }

    let normalized = trimmed.replace('/', "\\");
    let upper = normalized.to_ascii_uppercase();
    if upper.starts_with("\\\\.\\") {
        return Err("Windows device paths are not supported".to_string());
    }
    if upper.starts_with("\\\\?\\") {
        return Err("Extended-length Windows paths are not supported".to_string());
    }

    for component in normalized
        .split('\\')
        .filter(|component| !component.is_empty())
    {
        if infrastructure::paths::is_windows_reserved_device_name(component) {
            let stem = component
                .split('.')
                .next()
                .unwrap_or(component)
                .trim_end_matches(' ')
                .to_ascii_uppercase();
            return Err(format!("{stem} is a reserved Windows device name"));
        }
    }

    Ok(())
}

pub(crate) fn validate_local_disk_source_path(path: &str) -> Result<(), String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("sourcePath is required".to_string());
    }
    if trimmed.contains('\0') {
        return Err("sourcePath contains a null byte".to_string());
    }
    match infrastructure::paths::parse_physical_drive_number(trimmed) {
        Some(Ok(_)) => Ok(()),
        Some(Err(())) => {
            let normalized = trimmed.replace('/', "\\");
            let suffix = &normalized[r"\\.\PhysicalDrive".len()..];
            if !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit()) {
                Err("localDisk sourcePath disk number is out of range".to_string())
            } else {
                Err("localDisk sourcePath must be \\\\.\\PhysicalDriveN".to_string())
            }
        }
        None => Err("localDisk sourcePath must be \\\\.\\PhysicalDriveN".to_string()),
    }
}

pub(crate) fn validate_export_destination_path(path: &str) -> Result<(), String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("destinationPath is required".to_string());
    }
    if trimmed.contains('\0') {
        return Err("destinationPath contains a null byte".to_string());
    }
    let normalized = trimmed.replace('/', "\\");
    let upper = normalized.to_ascii_uppercase();
    if upper.starts_with("\\\\.\\") || upper.starts_with("\\\\?\\") {
        return Err("device destination paths are not supported".to_string());
    }
    Ok(())
}
