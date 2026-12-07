use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostPolicy {
    pub enabled: bool,
    pub disabled_tools: BTreeSet<String>,
}

impl Default for HostPolicy {
    fn default() -> Self {
        Self {
            enabled: true,
            disabled_tools: BTreeSet::new(),
        }
    }
}

impl HostPolicy {
    pub fn allows(&self, name: &str) -> bool {
        self.enabled && !self.disabled_tools.contains(name)
    }
}
