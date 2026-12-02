use std::{
    path::PathBuf,
    sync::{Mutex, MutexGuard},
};

use chrono::Utc;
use domain::{CaseId, CaseMeta};
use persistence_sqlite::repositories::case_repo::CaseRepo;

pub struct Fixture {
    pub connection: rusqlite::Connection,
    pub case_id: CaseId,
    pub root: tempfile::TempDir,
    _capture_gate: MutexGuard<'static, ()>,
}

static CAPTURE_GATE: Mutex<()> = Mutex::new(());

impl Fixture {
    pub fn new() -> Self {
        let capture_gate = CAPTURE_GATE.lock().unwrap();
        let parent =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test-structure-runtime");
        std::fs::create_dir_all(&parent).unwrap();
        let root = tempfile::tempdir_in(parent).unwrap();
        std::fs::create_dir_all(root.path().join("artifacts/objects")).unwrap();
        let connection = persistence_sqlite::open_or_create(&root.path().join("app.db")).unwrap();
        persistence_sqlite::runner::run_all(&connection).unwrap();
        let case_id = CaseId(uuid::Uuid::new_v4().to_string());
        CaseRepo::new(&connection)
            .create(&CaseMeta {
                id: case_id.clone(),
                name: "Structure runtime".into(),
                number: None,
                examiner: None,
                notes: None,
                created_at: Utc::now(),
                updated_at: Utc::now(),
            })
            .unwrap();
        Self {
            root,
            connection,
            case_id,
            _capture_gate: capture_gate,
        }
    }
}
