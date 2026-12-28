use super::QuerySources;

impl QuerySources<'_> {
    pub(crate) fn resident_sessions(&self) -> usize {
        self.sessions.len()
    }
}
