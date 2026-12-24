//! Bounded Git/GitLab metadata entry points; format-specific parsers live separately.

mod commit;
mod config;
pub(crate) mod model;
mod reflog;
mod refs;

use crate::LinuxArtifactError;
pub use model::GitRecord;
use model::{error, object_id, record, MAX_TEXT_BYTES};
use std::io::Read;

#[derive(Clone, Copy)]
enum GitInput {
    GitLab,
    Config,
    Head,
    Ref,
    Reflog,
    LooseObject,
}

fn classify(path: &str) -> Option<GitInput> {
    let path = path.replace('\\', "/");
    let path = format!("/{}", path.trim_start_matches('/')).to_ascii_lowercase();
    if path.contains("/etc/gitlab/") || path.contains("/var/log/gitlab/") {
        return Some(GitInput::GitLab);
    }
    if path.ends_with("/.gitmodules") {
        return Some(GitInput::Config);
    }
    let (_, relative) = path.rsplit_once("/.git/")?;
    match relative {
        "config" => Some(GitInput::Config),
        "head" => Some(GitInput::Head),
        "packed-refs" => Some(GitInput::Ref),
        _ if relative.starts_with("refs/") && !relative.ends_with('/') => Some(GitInput::Ref),
        _ if relative.starts_with("logs/") && !relative.ends_with('/') => Some(GitInput::Reflog),
        _ => {
            let (fanout, leaf) = relative.strip_prefix("objects/")?.split_once('/')?;
            (fanout.len() == 2
                && matches!(leaf.len(), 38 | 62)
                && fanout
                    .bytes()
                    .chain(leaf.bytes())
                    .all(|b| b.is_ascii_hexdigit()))
            .then_some(GitInput::LooseObject)
        }
    }
}

pub fn supports_git_artifact_path(path: &str) -> bool {
    classify(path).is_some()
}

fn require_format(path: &str) -> Result<GitInput, LinuxArtifactError> {
    classify(path).ok_or_else(|| LinuxArtifactError::Unsupported {
        parser: "git.metadata",
        message: "no parser for this repository metadata file".into(),
    })
}

pub fn parse_git_text(path: &str, text: &str) -> Vec<GitRecord> {
    parse_git_text_checked(path, text).unwrap_or_default()
}

pub fn parse_git_bytes(path: &str, bytes: &[u8]) -> Vec<GitRecord> {
    parse_git_bytes_checked(path, bytes).unwrap_or_default()
}

pub fn parse_git_text_checked(
    path: &str,
    text: &str,
) -> Result<Vec<GitRecord>, LinuxArtifactError> {
    if text.len() > MAX_TEXT_BYTES {
        return Err(error("Git metadata exceeds 1 MiB"));
    }
    let format = require_format(path)?;
    let normalized = format!("/{}", path.replace('\\', "/").trim_start_matches('/'));
    match format {
        GitInput::GitLab => crate::gitlab::parse(&normalized.to_ascii_lowercase(), text),
        GitInput::Config => config::parse(text),
        GitInput::Head => {
            let value = text.trim();
            let mut item = record("GitHead", 1, 0);
            item.fields.insert("head".into(), value.into());
            if let Some(reference) = refs::symbolic_target(value) {
                item.fields.insert("ref".into(), reference.into());
            } else if object_id(value) {
                item.fields
                    .insert("commitHash".into(), value.to_ascii_lowercase());
            } else {
                return Err(error("invalid HEAD"));
            }
            Ok(vec![item])
        }
        GitInput::Ref => refs::parse(&normalized, text),
        GitInput::Reflog => reflog::parse(text),
        GitInput::LooseObject => commit::parse(text),
    }
}

pub fn parse_git_bytes_checked(
    path: &str,
    bytes: &[u8],
) -> Result<Vec<GitRecord>, LinuxArtifactError> {
    let normalized = path.replace('\\', "/").to_ascii_lowercase();
    if matches!(require_format(path)?, GitInput::LooseObject) {
        let mut payload = Vec::new();
        flate2::read::ZlibDecoder::new(bytes)
            .take(MAX_TEXT_BYTES as u64 + 1)
            .read_to_end(&mut payload)?;
        if payload.len() > MAX_TEXT_BYTES {
            return Err(error("loose commit exceeds 1 MiB"));
        }
        let separator = payload
            .iter()
            .position(|byte| *byte == 0)
            .ok_or_else(|| error("loose object has no header terminator"))?;
        let header = std::str::from_utf8(&payload[..separator])
            .map_err(|_| error("invalid loose object header"))?;
        let length = header
            .strip_prefix("commit ")
            .ok_or_else(|| LinuxArtifactError::Unsupported {
                parser: "git.object",
                message: "only loose commit objects are metadata records".into(),
            })?
            .parse::<usize>()
            .map_err(|_| error("invalid loose object size"))?;
        let body = &payload[separator + 1..];
        if body.len() != length {
            return Err(error("loose commit declared size differs from body"));
        }
        return parse_git_text_checked(
            path,
            std::str::from_utf8(body).map_err(|_| error("commit is not UTF-8"))?,
        );
    }
    let mut decoded = Vec::new();
    let bytes = if normalized.ends_with(".gz") {
        flate2::read::MultiGzDecoder::new(bytes)
            .take(MAX_TEXT_BYTES as u64 + 1)
            .read_to_end(&mut decoded)?;
        decoded.as_slice()
    } else {
        bytes
    };
    parse_git_text_checked(
        path,
        std::str::from_utf8(bytes).map_err(|_| error("Git metadata is not UTF-8"))?,
    )
}

#[cfg(test)]
#[path = "../tests/unit/git.rs"]
mod tests;
