//! Evidence path normalization helpers.
//!
//! Catalog paths carry synthetic root prefixes (partition markers, volume
//! labels, Linux single-disk roots). These helpers strip those prefixes so
//! callers can match evidence paths against canonical absolute patterns.

/// Returns the evidence-relative absolute path without synthetic catalog roots.
pub fn evidence_relative_path(path: &str) -> String {
    evidence_relative_unix_path(&path.replace('\\', "/"))
}

pub fn evidence_relative_unix_path(path: &str) -> String {
    let normalized = strip_synthetic_root_prefix(path);
    if normalized.starts_with('/') {
        normalized
    } else {
        format!("/{normalized}")
    }
}

fn strip_synthetic_root_prefix(path: &str) -> String {
    let mut path = path.trim().trim_start_matches('/').to_string();
    let had_partition_marker = if let Some(stripped) = strip_partition_marker_prefix(&path) {
        path = stripped.to_string();
        true
    } else {
        false
    };
    let components = path
        .split('/')
        .filter(|component| !component.is_empty())
        .collect::<Vec<_>>();

    if components
        .first()
        .is_some_and(|component| is_linux_root_component(component))
        || !looks_like_synthetic_linux_prefix(&components, had_partition_marker)
    {
        return path;
    }

    let Some(index) = linux_root_start_index(&components) else {
        return path;
    };
    if index == 0 {
        path
    } else {
        components[index..].join("/")
    }
}

pub fn strip_partition_marker_prefix(path: &str) -> Option<&str> {
    let path = path.trim_start();
    let rest = path.strip_prefix("[P")?;
    let (partition, after_partition) = rest.split_once(']')?;
    if partition.is_empty() || !partition.chars().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    let stripped = after_partition.trim_start_matches(['/', '\\']);
    (!stripped.is_empty()).then_some(stripped)
}

/// Returns `true` if the stem of `name` (before the first `.`, trimmed of trailing spaces)
/// matches a reserved Windows DOS device name (`CON`, `PRN`, `AUX`, `NUL`, `COM1`-`COM9`, `LPT1`-`LPT9`).
pub fn is_windows_reserved_device_name(name: &str) -> bool {
    const RESERVED: &[&str] = &[
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    let stem = name
        .split('.')
        .next()
        .unwrap_or(name)
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    RESERVED.contains(&stem.as_str())
}

/// Parses a Windows `\\.\PhysicalDriveN` path (case-insensitive prefix, `/` or `\` separators).
/// Returns `Some(Ok(n))` when valid, `Some(Err(()))` when the prefix matches but `N` is invalid or overflows `u32`,
/// and `None` when the path does not have the `\\.\PhysicalDrive` prefix.
pub fn parse_physical_drive_number(path: &str) -> Option<Result<u32, ()>> {
    let normalized = path.trim().replace('/', "\\");
    let prefix = r"\\.\PhysicalDrive";
    let has_prefix = normalized
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix));
    if !has_prefix {
        return None;
    }
    let suffix = &normalized[prefix.len()..];
    if suffix.is_empty() || !suffix.bytes().all(|byte| byte.is_ascii_digit()) {
        return Some(Err(()));
    }
    Some(suffix.parse::<u32>().map_err(|_| ()))
}

/// Canonicalizes `path`, falling back to canonicalizing the nearest existing ancestor
/// and re-attaching non-existent trailing components.
pub fn canonicalize_or_resolve(path: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    match std::fs::canonicalize(path) {
        Ok(canonical) => Ok(canonical),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let parent = path.parent().ok_or_else(|| {
                std::io::Error::new(
                    error.kind(),
                    format!("cannot resolve path without parent: {error}"),
                )
            })?;
            let file_name = path.file_name().ok_or_else(|| {
                std::io::Error::new(
                    error.kind(),
                    format!("cannot resolve path without file name: {error}"),
                )
            })?;
            let base = if parent.as_os_str().is_empty() {
                std::fs::canonicalize(std::env::current_dir()?)?
            } else {
                canonicalize_or_resolve(parent)?
            };
            Ok(base.join(file_name))
        }
        Err(error) => Err(error),
    }
}

fn looks_like_synthetic_linux_prefix(components: &[&str], had_partition_marker: bool) -> bool {
    had_partition_marker
        || components
            .first()
            .is_some_and(|component| looks_like_partition_or_volume_root(component))
        || (components.len() >= 3
            && components[1].eq_ignore_ascii_case("root")
            && !is_linux_root_component(components[0]))
}

fn looks_like_partition_or_volume_root(component: &str) -> bool {
    let lower = component.to_ascii_lowercase();
    lower.starts_with("partition ") || lower.starts_with("volume")
}

fn linux_root_start_index(components: &[&str]) -> Option<usize> {
    for (index, component) in components.iter().enumerate() {
        if !is_linux_root_component(component) {
            continue;
        }
        if component.eq_ignore_ascii_case("root")
            && index > 0
            && components
                .get(index + 1)
                .is_some_and(|next| is_linux_root_component(next))
        {
            continue;
        }
        return Some(index);
    }
    None
}

fn is_linux_root_component(component: &str) -> bool {
    matches!(
        component.to_ascii_lowercase().as_str(),
        "bin"
            | "boot"
            | "dev"
            | "etc"
            | "home"
            | "lib"
            | "lib64"
            | "opt"
            | "root"
            | "run"
            | "sbin"
            | "srv"
            | "tmp"
            | "usr"
            | "var"
    )
}
