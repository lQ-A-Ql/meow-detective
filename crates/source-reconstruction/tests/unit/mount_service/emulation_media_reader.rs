#[path = "registered_case.rs"]
mod registered_case;

use std::io::Read;

use domain::DataSourceKind;
use persistence_source::fjall::instrumentation::ProcessMeasurement;
use registered_case::RegisteredCase;

#[test]
fn raw_and_e01_block_ranges_validate_the_source_only_at_delivery_boundaries() {
    let e01_path = testing::fixtures::tiny_e01_image();
    let mut e01_bytes = Vec::new();
    image_e01::E01Reader::open(&e01_path)
        .unwrap()
        .read_to_end(&mut e01_bytes)
        .unwrap();
    assert!(e01_bytes.len() >= 1024);
    for fixture in [
        RegisteredCase::new(&e01_bytes),
        RegisteredCase::from_image(&e01_bytes, DataSourceKind::E01, |path| {
            std::fs::copy(&e01_path, path).unwrap();
        }),
    ] {
        let scope = crate::mount_service::service::catalog_scope(
            &fixture.connection,
            fixture.root.path(),
            &fixture.reference,
        )
        .unwrap();
        let parent = super::prepare_media_parent(
            &fixture.connection,
            fixture.root.path(),
            &fixture.case,
            &fixture.source,
            &scope,
        )
        .unwrap();
        let validation_reads = {
            let measurement = ProcessMeasurement::start().unwrap();
            scope.validate_cached().unwrap();
            measurement.snapshot().point_reads
        };
        assert!(validation_reads > 0);
        for length in [512, e01_bytes.len()] {
            let mut output = vec![0; length];
            let measurement = ProcessMeasurement::start().unwrap();
            parent.provider.read_exact_at(0, &mut output).unwrap();
            assert_eq!(output, e01_bytes[..length]);
            assert_eq!(measurement.snapshot().point_reads, 2 * validation_reads);
        }
        fixture.replace_revision();
        let mut output = [0xa5; 512];
        assert!(parent.provider.read_exact_at(0, &mut output).is_err());
        assert_eq!(output, [0; 512]);
    }
}
