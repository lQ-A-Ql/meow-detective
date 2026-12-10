use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;

impl super::native::NativeDerived {
    pub fn parent_bytes(&self) -> u64 {
        self.parents
            .iter()
            .map(|parent| {
                SourceRevisionRepo::new(&self.case.connection)
                    .current(&parent.case_id, &parent.source_id)
                    .unwrap()
                    .1
                    .logical_size
            })
            .sum()
    }
}
