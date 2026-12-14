use artifacts_linux::{
    resolve_os_release, LinuxArtifactError, OsReleaseFileInput, OsReleaseInfo,
    MAX_OS_RELEASE_BYTES, OS_RELEASE_PATHS,
};
use evidence_access::file_service::{read_file_bytes_for_case, SourceReadContext};

pub fn from_catalog(
    entries: &[domain::FileEntry],
    context: &mut SourceReadContext<'_>,
) -> Result<Option<OsReleaseInfo>, LinuxArtifactError> {
    use infrastructure::paths::evidence_relative_path;
    let mut roots = std::collections::BTreeSet::new();
    for entry in entries
        .iter()
        .filter(|entry| !entry.deleted && !entry.encrypted)
    {
        let relative = evidence_relative_path(&entry.path);
        for path in OS_RELEASE_PATHS {
            if relative == format!("/{path}") {
                if let Some(root) = entry.path.strip_suffix(path) {
                    roots.insert(root.to_string());
                }
            }
        }
    }
    if roots.len() > 1 {
        return Err(invalid("multiple filesystem roots have OS identities"));
    }
    let Some(root) = roots.into_iter().next() else {
        return Ok(None);
    };
    resolve_os_release(|path| {
        let full_path = format!("{root}{path}");
        let Some(entry) = entries
            .iter()
            .find(|entry| entry.path == full_path && !entry.deleted && !entry.encrypted)
        else {
            return Ok(None);
        };
        let size = entry
            .size
            .ok_or_else(|| invalid("input size is unavailable"))?;
        if size > MAX_OS_RELEASE_BYTES as u64 {
            return Err(invalid("input exceeds byte limit"));
        }
        let bytes =
            read_file_bytes_for_case(&mut *context, &entry.id, 0, MAX_OS_RELEASE_BYTES as u32 + 1)
                .map_err(|error| {
                    tracing::warn!(%error, "OS identity evidence could not be read");
                    invalid("evidence input could not be read")
                })?;
        if bytes.len() as u64 != size {
            return Err(invalid("input was truncated"));
        }
        Ok(Some(OsReleaseFileInput {
            unix_mode: entry.unix_mode,
            bytes,
        }))
    })
}

fn invalid(message: &str) -> LinuxArtifactError {
    LinuxArtifactError::ParseError {
        parser: "os-release",
        message: message.into(),
    }
}
