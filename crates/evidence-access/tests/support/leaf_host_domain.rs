use std::{fs::File, io::Read, sync::atomic::AtomicBool};

use evidence_core::EvidenceReader;
use source_kernel::source_runtime::global_leaf_admission;
use source_kernel::source_runtime::identify_host_io_domain as identify;

use super::support::{demand, registered_source::bytes, Fixture};

fn verify_registered_host_domain(e01: bool) {
    let fixture = Fixture::new();
    let (source, expected, path) = if e01 {
        fixture.e01_source("host-domain-e01")
    } else {
        let expected = bytes();
        let source = fixture.source("host-domain-raw", &expected, &[]);
        (source, expected, fixture.path("host-domain-raw"))
    };
    let scope = evidence_access::structure_access::acquire_registered_scope(
        &fixture.conn,
        fixture.root.path(),
        &source,
    )
    .unwrap();
    let actual = scope.host_io_domain().unwrap();
    assert!(
        actual.as_known().is_some(),
        "the real local backing must identify storage"
    );
    assert_eq!(actual, identify([&File::open(path).unwrap()]).unwrap());
    let cancel = AtomicBool::new(false);
    let access = evidence_access::structure_access::plan_registered_access(
        &fixture.conn,
        fixture.root.path(),
        evidence_access::structure_access::RegisteredAccessRequest {
            demand: demand(
                &source,
                expected.len() as u64,
                &[(0, expected.len() as u64)],
                "host-domain-consumer",
            ),
            file_id: None,
        },
        &cancel,
    )
    .unwrap();
    let mut reader =
        evidence_access::structure_access::open_verified_view(access, &cancel).unwrap();
    reader.configure_fresh_read();
    let before = global_leaf_admission().snapshot();
    let mut content = Vec::new();
    reader.read_to_end(&mut content).unwrap();
    let after = global_leaf_admission().snapshot();
    assert_eq!(content, expected);
    let stored = reader.read_metrics().stored_bytes;
    assert!(stored > 0);
    assert_eq!(
        after.completed_known_service_bytes - before.completed_known_service_bytes,
        u128::from(stored),
    );
    assert_eq!(
        after.completed_unknown_service_bytes,
        before.completed_unknown_service_bytes,
    );
    assert_eq!(after.callers, 0);
    assert_eq!(
        source_kernel::resources::global_pool()
            .snapshot()
            .0
            .io_domains,
        0
    );
    scope.validate_full().unwrap();
}

#[test]
fn registered_raw_production_leaf_reads_use_the_actual_known_host_domain() {
    if super::isolated_process::run_in_child(
        "leaf_host_domain::registered_raw_production_leaf_reads_use_the_actual_known_host_domain",
        &[],
    ) {
        return;
    }
    verify_registered_host_domain(false);
}

#[test]
fn registered_e01_production_leaf_reads_use_the_actual_known_host_domain() {
    if super::isolated_process::run_in_child(
        "leaf_host_domain::registered_e01_production_leaf_reads_use_the_actual_known_host_domain",
        &[],
    ) {
        return;
    }
    verify_registered_host_domain(true);
}
