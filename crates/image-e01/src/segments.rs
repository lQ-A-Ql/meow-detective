use std::{
    io,
    path::{Path, PathBuf},
};

pub fn existing_segment_paths(path: &Path, max_segments: u32) -> io::Result<Vec<PathBuf>> {
    if max_segments == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "E01 segment limit must be positive",
        ));
    }
    let mut paths = Vec::new();
    for index in 1..=max_segments.saturating_add(1) {
        let candidate = crate::segment_path(path, index);
        if candidate.try_exists()? {
            paths.push(candidate);
        } else {
            break;
        }
    }
    if paths.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "E01 first segment is unavailable",
        ));
    }
    if paths.len() == max_segments.saturating_add(1) as usize {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "E01 segment count exceeds the supported limit",
        ));
    }
    Ok(paths)
}
