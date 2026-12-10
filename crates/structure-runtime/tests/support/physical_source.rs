use evidence_access as evidence;
use std::path::PathBuf;

use domain::structure::SourceRevisionRef;
use domain::DataSourceKind;

#[path = "../../../evidence-access/tests/support/registered_source.rs"]
pub(crate) mod registered_source;
pub use registered_source::Fixture;

impl Fixture {
    pub fn e01_source(&self, id: &str) -> (SourceRevisionRef, Vec<u8>, PathBuf) {
        use std::io::Read;
        let input = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/fixtures/public-small/e01/tiny.E01");
        let path = self.root.path().join(format!("{id}.E01"));
        std::fs::copy(input, &path).unwrap();
        let mut bytes = Vec::new();
        image_e01::E01Reader::open(&path)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        (
            self.register(id, DataSourceKind::E01, path.clone(), &bytes, &[]),
            bytes,
            path,
        )
    }
}
