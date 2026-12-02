#![cfg(windows)]

#[path = "support/host_io_domains.rs"]
mod support;

use std::{fs::File, path::PathBuf};

use source_kernel::source_runtime::host_io_domain::identify;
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
