use super::*;

impl PendingBindings {
    pub(crate) fn new(limit: usize) -> Result<Self, FrontierError> {
        Self::with_limits(limit, limit)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.candidates.is_empty()
    }

    pub(crate) fn get(
        &self,
        candidate_id: &str,
    ) -> Result<Option<&BTreeSet<BindingPrerequisite>>, FrontierError> {
        require_text(candidate_id, "candidate_id")?;
        Ok(self.candidates.get(candidate_id))
    }

    pub(crate) fn replace(
        &mut self,
        candidate_id: &str,
        prerequisites: BTreeSet<BindingPrerequisite>,
    ) -> Result<bool, FrontierError> {
        validate_candidate(candidate_id, &prerequisites)?;
        let existing = self
            .candidates
            .get(candidate_id)
            .ok_or(FrontierError::MissingCandidate)?;
        if existing == &prerequisites {
            return Ok(false);
        }
        self.validate_prerequisite_capacity(
            self.prerequisite_count - existing.len(),
            prerequisites.len(),
        )?;
        self.remove(candidate_id)?;
        self.insert_candidate(candidate_id.to_owned(), prerequisites);
        Ok(true)
    }
}
