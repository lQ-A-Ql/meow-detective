use super::evidence;
use std::path::{Path, PathBuf};

use domain::{
    structure::{
        ByteRange, ByteRangeSet, ReadDemand, ReadIntent, ReadPriority, ReadVerification,
        SourceRevisionRef, StructureAttemptRef,
    },
    DataSourceKind,
};

#[path = "registered_source.rs"]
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

pub fn demand(
    source: &SourceRevisionRef,
    size: u64,
    ranges: &[(u64, u64)],
    consumer: &str,
) -> ReadDemand {
    ReadDemand::new(
        source.clone(),
        format!("source-revision:{}:{}", source.source_id, source.revision),
        ReadIntent::ContentRead,
        ByteRangeSet::new(
            size,
            ranges
                .iter()
                .map(|(start, length)| ByteRange::new(*start, *length).unwrap()),
        )
        .unwrap(),
        ReadPriority::Interactive,
        None,
        true,
        vec![consumer.into()],
        ReadVerification::ContentDigest,
    )
    .unwrap()
    .with_attempt(attempt())
    .unwrap()
}

pub fn attempt() -> StructureAttemptRef {
    StructureAttemptRef {
        attempt_id: "verification-attempt".into(),
        owner: "verification-owner".into(),
    }
}

pub fn raw(path: &Path) -> Box<dyn evidence_core::EvidenceReader> {
    Box::new(evidence_core::RawImageReader::open(path).unwrap())
}
