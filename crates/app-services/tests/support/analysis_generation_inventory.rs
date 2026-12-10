use std::collections::BTreeSet;

use super::fixture::AnalysisCase;

impl AnalysisCase {
    pub fn generations(&self) -> BTreeSet<String> {
        std::fs::read_dir(persistence_source::control::paths::source_dir(
            &self.root,
            &self.source_id,
        ))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_str().unwrap().to_owned())
        .filter(|name| name.starts_with("source.fjall"))
        .collect()
    }
}
