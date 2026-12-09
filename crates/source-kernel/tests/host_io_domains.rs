#![cfg(windows)]

#[path = "support/host_io_domains.rs"]
mod support;

use std::{fs::File, path::PathBuf};

use source_kernel::source_runtime::identify_host_io_domain as identify;
use support::{fixture, verify_shared_domain, Source};

#[test]
fn actual_raw_and_e01_handles_resolve_the_same_known_storage_device_set() {
    let (_root, raw, e01) = fixture();
    assert!(
        raw.domain.as_known().is_some(),
        "local test backing has no identified physical device"
    );
    assert!(!raw.domain.device_keys().is_empty());
    assert_eq!(raw.domain, e01.domain);
    verify_shared_domain(&raw, &e01, 1);
}

#[test]
fn windows_character_device_remains_unresolved_by_native_storage_queries() {
    let file = File::open("NUL").unwrap();
    assert!(identify([&file]).unwrap().as_known().is_none());
}

#[test]
fn actual_hard_link_aliases_share_the_same_storage_capacity() {
    let (root, first, _) = fixture();
    let alias = root.path().join("alias.raw");
    std::fs::hard_link(root.path().join("source.raw"), &alias).unwrap();
    let second = Source::new(alias, false);
    assert_eq!(first.domain, second.domain);
    verify_shared_domain(&first, &second, 1);
}

#[test]
fn native_segmented_e01_binds_every_segment_to_its_actual_storage_device() {
    let (root, raw, _) = fixture();
    let path = root.path().join("segmented.E01");
    for index in 1..=4 {
        let input = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../testdata/fixtures/public-small/e01/segmented")
            .join(format!("segmented.E{index:02}.gz"));
        std::io::copy(
            &mut flate2::read::GzDecoder::new(File::open(input).unwrap()),
            &mut File::create(image_e01::segment_path(&path, index)).unwrap(),
        )
        .unwrap();
    }
    let files = image_e01::existing_segment_paths(&path, 4)
        .unwrap()
        .iter()
        .map(|path| File::open(path).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(files.len(), 4);
    let combined = identify(&files).unwrap();
    assert_eq!(combined, raw.domain);
    let source = Source::new(path, true);
    assert_eq!(source.domain, combined);
    verify_shared_domain(&raw, &source, 1);
}

#[test]
#[ignore = "requires FORENSICS_HOST_IO_DISTINCT_FILE on a proven different native device"]
fn distinct_native_devices_run_together_and_multibacking_respects_shared_capacity() {
    let (_root, first, _) = fixture();
    let other = PathBuf::from(std::env::var_os("FORENSICS_HOST_IO_DISTINCT_FILE").unwrap());
    let second = Source::new(other, false);
    support::verify_independent_domains(&first, &second);
    let (combined, single) = support::overlapping_sources(&first, &second);
    verify_shared_domain(&combined, &single, 1);
}

#[test]
#[ignore = "requires FORENSICS_HOST_IO_UNKNOWN_RAW on a real remote or unresolved virtual volume"]
fn actual_remote_or_virtual_raw_keeps_unknown_domain_serial_admission() {
    let path = PathBuf::from(std::env::var_os("FORENSICS_HOST_IO_UNKNOWN_RAW").unwrap());
    let first = Source::new(path.clone(), false);
    let second = Source::new(path, false);
    assert!(
        first.domain.as_known().is_none(),
        "the explicit backing must have unresolved storage"
    );
    verify_shared_domain(&first, &second, 2);
}
