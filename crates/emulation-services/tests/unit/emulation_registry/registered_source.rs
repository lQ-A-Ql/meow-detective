use crate::tests::registered_case::RegisteredCase;
use domain::{structure::SourceRevisionRef, DataSource};
use persistence_sqlite::{repositories::CaseRepo, CaseReadSession, CaseWriteSession};
use source_kernel::source_db::ActiveCase;

pub struct RegisteredSource {
    pub active: ActiveCase,
    pub source: DataSource,
    pub reference: SourceRevisionRef,
    _fixture: RegisteredCase,
}

impl RegisteredSource {
    pub fn new(bytes: &[u8]) -> Self {
        let fixture = RegisteredCase::new(bytes);
        let root = fixture.root.path().to_path_buf();
        let connection = CaseWriteSession::open_existing(&root.join("app.db")).unwrap();
        let meta = CaseRepo::new(&connection).list_all().unwrap().remove(0);
        let active = ActiveCase::new(meta, root, connection);
        Self {
            active,
            source: fixture.source.clone(),
            reference: fixture.reference.clone(),
            _fixture: fixture,
        }
    }

    pub fn resources(&self, recovery: bool) -> crate::emulation_plan::PreparedEmulationResources {
        let mut connection = CaseReadSession::open(&self.active.db_path()).unwrap();
        crate::emulation_plan::EmulationService::new(
            &mut connection,
            &self.active.case_root,
            &self.active.meta.id,
        )
        .prepare(&self.source.id, recovery)
        .unwrap()
    }
}
