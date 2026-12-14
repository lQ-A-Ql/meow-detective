use crate::LinuxArtifactError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const OS_RELEASE_PATHS: [&str; 2] = ["etc/os-release", "usr/lib/os-release"];
pub const MAX_OS_RELEASE_BYTES: usize = 64 * 1024;
const MAX_SYMLINK_DEPTH: usize = 8;

#[derive(Debug, Clone)]
pub struct OsReleaseFileInput {
    pub unix_mode: Option<u32>,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OsReleaseInfo {
    pub pretty_name: Option<String>,
    pub id: Option<String>,
    pub version_id: Option<String>,
    pub fields: BTreeMap<String, String>,
}

pub fn parse_os_release(content: &str) -> Result<OsReleaseInfo, LinuxArtifactError> {
    if content.len() > MAX_OS_RELEASE_BYTES || content.contains('\0') {
        return Err(parse_error("invalid input size or NUL byte"));
    }
    let mut fields = BTreeMap::new();
    for (index, line) in content.lines().enumerate() {
        let line = line.trim();
        let decoded = match line.parse::<etc_os_release::OsReleaseLine<'static>>() {
            Ok(decoded) => decoded,
            Err(never) => match never {},
        };
        if let Some(entry) = decoded.into_entry() {
            if entry.key().is_empty() {
                return Err(parse_error("empty field name"));
            }
            // The POSIX lexer owns quote/escape handling and performs no variable expansion.
            let words = shlex::split(line).ok_or_else(|| parse_error("invalid field quoting"))?;
            let [assignment] = words.as_slice() else {
                return Err(parse_error("field is not one assignment"));
            };
            let value = assignment
                .strip_prefix(&format!("{}=", entry.key()))
                .ok_or_else(|| parse_error("invalid field assignment"))?;
            fields.insert(entry.key().to_owned(), value.to_owned());
        } else if !line.is_empty() && !line.starts_with('#') {
            return Err(parse_error(&format!("unrecognized line {}", index + 1)));
        }
    }
    if !fields.contains_key("ID") && !fields.contains_key("NAME") {
        return Err(parse_error("missing ID and NAME fields"));
    }
    Ok(OsReleaseInfo {
        pretty_name: fields.get("PRETTY_NAME").cloned(),
        id: fields.get("ID").cloned(),
        version_id: fields.get("VERSION_ID").cloned(),
        fields,
    })
}

pub fn parse_os_release_bytes(content: &[u8]) -> Result<OsReleaseInfo, LinuxArtifactError> {
    let content = std::str::from_utf8(content).map_err(|_| parse_error("invalid UTF-8"))?;
    parse_os_release(content)
}

/// Resolve and parse the primary Linux OS identity file (`etc/os-release`,
/// falling back to `usr/lib/os-release`), following bounded relative/absolute
/// POSIX symlinks inside the target root.
pub fn resolve_os_release(
    mut load: impl FnMut(&str) -> Result<Option<OsReleaseFileInput>, LinuxArtifactError>,
) -> Result<Option<OsReleaseInfo>, LinuxArtifactError> {
    let mut selected = None;
    for path in OS_RELEASE_PATHS {
        if let Some(input) = load(path)? {
            selected = Some((path.to_string(), input));
            break;
        }
    }
    let Some((mut path, mut input)) = selected else {
        return Ok(None);
    };
    for _ in 0..MAX_SYMLINK_DEPTH {
        if input
            .unix_mode
            .is_some_and(|mode| mode & 0o170000 == 0o120000)
        {
            let target = std::str::from_utf8(&input.bytes)
                .map_err(|_| parse_error("invalid symlink encoding"))?;
            path = resolve_symlink(&path, target)?;
            input = load(&path)?.ok_or_else(|| parse_error("symlink target is unavailable"))?;
        } else {
            return parse_os_release_bytes(&input.bytes).map(Some);
        }
    }
    Err(parse_error("symlink depth exceeds limit"))
}

fn resolve_symlink(path: &str, target: &str) -> Result<String, LinuxArtifactError> {
    if target.is_empty() || target.contains('\0') {
        return Err(parse_error("invalid symlink target"));
    }
    let mut components = if target.starts_with('/') {
        Vec::new()
    } else {
        path.rsplit_once('/')
            .map(|(parent, _)| parent.split('/').collect::<Vec<_>>())
            .ok_or_else(|| parse_error("invalid source path"))?
    };
    for component in target.split('/') {
        match component {
            "" | "." => {}
            ".." => {
                if components.pop().is_none() {
                    return Err(parse_error("symlink escapes filesystem root"));
                }
            }
            component => components.push(component),
        }
    }
    Ok(components.join("/"))
}

fn parse_error(message: &str) -> LinuxArtifactError {
    LinuxArtifactError::ParseError {
        parser: "os-release",
        message: message.into(),
    }
}
