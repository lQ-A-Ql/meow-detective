use super::support::Fixture;
use domain::{structure::SourceRevisionRef, DataSourceKind};
use std::path::PathBuf;

impl Fixture {
    pub fn segmented_e01_source(&self, id: &str) -> (SourceRevisionRef, Vec<u8>, PathBuf) {
        let path = self.root.path().join(format!("{id}.E01"));
        let input = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/fixtures/public-small/e01/segmented");
        for index in 1..=4 {
            let compressed =
                std::fs::File::open(input.join(format!("segmented.E{index:02}.gz"))).unwrap();
            let target = image_e01::segment_path(&path, index);
            std::io::copy(
                &mut flate2::read::GzDecoder::new(compressed),
                &mut std::fs::File::create(target).unwrap(),
            )
            .unwrap();
        }
        let bytes = (0..3 * 1024 * 1024)
            .map(|index| (index % 251) as u8)
            .collect::<Vec<_>>();
        (
            self.register(id, DataSourceKind::E01, path.clone(), &bytes, &[]),
            bytes,
            path,
        )
    }
}
