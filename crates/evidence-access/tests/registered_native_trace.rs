#[path = "support/isolated_process.rs"]
mod isolated_process;
#[allow(dead_code)]
#[path = "support/registered_verification.rs"]
mod support;
use evidence_access as evidence;
#[path = "support/segmented_e01_source.rs"]
mod segmented_e01_source;
#[path = "support/native_trace_observer.rs"]
mod trace;

use std::{
    io::{self, Read, Seek, SeekFrom, Write},
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::{ByteRange, NativeReadServiceKind, NativeReadTraceKind, ReadOperation};
use evidence_access::structure_access::{open_verified_view, plan_registered_read_operations};
use evidence_core::{EvidenceReader, PartitionWindowReader};
use sha2::{Digest, Sha256};
use source_kernel::source_runtime::leaf_admission::global_leaf_admission;
use support::registered_source::bytes;
use support::{demand, Fixture};
use trace::Observer;

#[test]
fn registered_raw_and_public_e01_execute_the_exact_queried_plan_and_original_bytes() {
    for e01 in [false, true] {
        let fixture = Fixture::new();
        let (source, bytes) = if e01 {
            let (source, bytes, _) = fixture.e01_source("trace-e01");
            (source, bytes)
        } else {
            let bytes = bytes();
            (fixture.source("trace-raw", &bytes, &[]), bytes)
        };
        let range = ByteRange::new(3, (bytes.len() as u64 - 3).min(8193)).unwrap();
        let cancel = AtomicBool::new(false);
        let selected = plan_registered_read_operations(
            &fixture.conn,
            fixture.root.path(),
            &source,
            range,
            &cancel,
        )
        .unwrap();
        assert_eq!(selected.operations.len(), 1);
        assert!(matches!(
            selected.operations[0].operation,
            ReadOperation::ReadBackingRange { .. }
        ));
        let access = trace::access(
            &fixture,
            demand(
                &source,
                bytes.len() as u64,
                &[(range.start(), range.length())],
                "physical-trace",
            ),
            &selected,
            &cancel,
        );
        let observer = Arc::new(Observer::new(&fixture, &access));
        let mut view = open_verified_view(access, &cancel).unwrap();
        view.configure_fresh_read();
        assert!(view.bind_operation_trace(observer.clone()).unwrap());
        let before = view.read_metrics().stored_bytes;
        let mut actual = vec![0; range.length() as usize];
        view.read_exact(&mut actual).unwrap();
        assert_eq!(actual, bytes[range.start() as usize..range.end() as usize]);
        let events = observer.events();
        assert_eq!(events.len(), 1);
        let event = &events[0];
        assert_eq!(event.attempt.operation_id, selected.root_operation_id);
        assert_eq!(
            event.attempt.plan_sha256,
            observer.binding.selected_plan.sha256
        );
        assert_eq!(event.attempt.range, range);
        assert_eq!(
            event.attempt.backing.as_ref().unwrap().capture.source,
            source
        );
        let success = event.result.as_ref().unwrap();
        assert_eq!(success.bytes_read, range.length());
        assert_eq!(success.output_sha256, hex::encode(Sha256::digest(&actual)));
        let service = success.service.as_ref().unwrap();
        assert_eq!(service.kind, NativeReadServiceKind::Loaded);
        assert_eq!(service.decoded_bytes, service.unit_range.length());
        assert_eq!(
            service.stored_bytes,
            view.read_metrics().stored_bytes - before
        );
        assert_eq!(
            service.unit_sha256.as_deref(),
            Some(
                hex::encode(Sha256::digest(
                    &bytes[service.unit_range.start() as usize..service.unit_range.end() as usize]
                ))
                .as_str()
            )
        );
        assert_eq!(observer.plans.lock().unwrap().len(), 1);
    }
}

#[test]
fn partition_windows_forward_native_trace_with_source_relative_read_ranges() {
    static ACTIVE: AtomicBool = AtomicBool::new(false);

    for e01 in [false, true] {
        let fixture = Fixture::new();
        let (source, content) = if e01 {
            let (source, content, _) = fixture.e01_source("partition-trace-e01");
            (source, content)
        } else {
            let content = bytes();
            (
                fixture.source("partition-trace-raw", &content, &[]),
                content,
            )
        };
        let source_range = ByteRange::new(0, content.len() as u64).unwrap();
        let selected = plan_registered_read_operations(
            &fixture.conn,
            fixture.root.path(),
            &source,
            source_range,
            &ACTIVE,
        )
        .unwrap();
        let access = trace::access(
            &fixture,
            demand(
                &source,
                content.len() as u64,
                &[(0, source_range.length())],
                "partition-trace",
            ),
            &selected,
            &ACTIVE,
        );
        let observer = Arc::new(Observer::new(&fixture, &access));
        let mut view = open_verified_view(access, &ACTIVE).unwrap();
        view.configure_fresh_read();
        let mut window = PartitionWindowReader::new(Box::new(view), 37, Some(1031)).unwrap();
        window.validate_read_scope().unwrap();
        assert!(window.bind_operation_trace(observer.clone()).unwrap());
        let mut output = [0xa5; 2048];
        assert_eq!(window.read(&mut output).unwrap(), 1031);
        assert_eq!(&output[..1031], &content[37..1068]);
        assert_eq!(&output[1031..], &[0xa5; 1017]);
        assert_eq!(window.read(&mut output).unwrap(), 0);

        let events = observer.events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].attempt.range, ByteRange::new(37, 1031).unwrap());
        assert_eq!(events[0].attempt.operation_id, selected.root_operation_id);
        assert_eq!(
            events[0].attempt.backing.as_ref().unwrap().capture.source,
            source
        );
        let success = events[0].result.as_ref().unwrap();
        assert_eq!(success.bytes_read, 1031);
        assert_eq!(
            success.output_sha256,
            hex::encode(Sha256::digest(&content[37..1068]))
        );
        assert_eq!(
            success.service.as_ref().unwrap().kind,
            NativeReadServiceKind::Loaded
        );
    }
}

#[test]
fn independent_raw_consumers_record_the_real_shared_unit_witness_and_no_invented_sequence() {
    if isolated_process::run_in_child(
        "independent_raw_consumers_record_the_real_shared_unit_witness_and_no_invented_sequence",
        &[],
    ) {
        return;
    }
    let fixture = Fixture::new();
    let bytes = bytes();
    let source = fixture.source("trace-shared", &bytes, &[]);
    let cancel = AtomicBool::new(false);
    let range = ByteRange::new(17, 4096).unwrap();
    let selected = plan_registered_read_operations(
        &fixture.conn,
        fixture.root.path(),
        &source,
        range,
        &cancel,
    )
    .unwrap();
    let before = source_kernel::source_runtime::leaf_cache::global_leaf_cache()
        .snapshot()
        .unwrap();
    let mut services = vec![];
    for index in 0..2 {
        let access = trace::access(
            &fixture,
            demand(
                &source,
                bytes.len() as u64,
                &[(17, 4096)],
                &format!("trace-{index}"),
            ),
            &selected,
            &cancel,
        );
        let observer = Arc::new(Observer::new(&fixture, &access));
        let mut view = open_verified_view(access, &cancel).unwrap();
        assert!(view.bind_operation_trace(observer.clone()).unwrap());
        let mut actual = [0; 4096];
        view.read_exact(&mut actual).unwrap();
        assert_eq!(actual, bytes[17..17 + 4096]);
        let events = observer.events();
        assert_eq!(events.len(), 1);
        let success = events[0].result.as_ref().unwrap();
        assert_eq!(success.cached_from, None);
        services.push(success.service.clone().unwrap());
    }
    let after = source_kernel::source_runtime::leaf_cache::global_leaf_cache()
        .snapshot()
        .unwrap();
    assert_eq!(after.loader_calls - before.loader_calls, 1);
    assert_eq!(services[0].kind, NativeReadServiceKind::Loaded);
    assert_eq!(services[1].kind, NativeReadServiceKind::VerifiedCache);
    assert_eq!(services[1].decoded_bytes, 0);
    assert_eq!(services[1].stored_bytes, 0);
    assert_eq!(services[0].unit_key, services[1].unit_key);
    assert_eq!(services[0].unit_range, services[1].unit_range);
    assert_eq!(services[0].unit_sha256, services[1].unit_sha256);
}

#[test]
fn raw_repeated_slice_references_its_actual_local_producer_and_preserves_selected_plan() {
    let fixture = Fixture::new();
    let bytes = bytes();
    let source = fixture.source("trace-local-cache", &bytes, &[]);
    let cancel = AtomicBool::new(false);
    let range = ByteRange::new(0, bytes.len() as u64).unwrap();
    let selected = plan_registered_read_operations(
        &fixture.conn,
        fixture.root.path(),
        &source,
        range,
        &cancel,
    )
    .unwrap();
    let access = trace::access(
        &fixture,
        demand(
            &source,
            bytes.len() as u64,
            &[(0, range.length())],
            "local-cache",
        ),
        &selected,
        &cancel,
    );
    let observer = Arc::new(Observer::new(&fixture, &access));
    let mut view = open_verified_view(access, &cancel).unwrap();
    assert!(view.bind_operation_trace(observer.clone()).unwrap());
    let mut first = [0; 4096];
    view.read_exact(&mut first).unwrap();
    assert_eq!(first, bytes[..4096]);
    view.seek(SeekFrom::Start(17)).unwrap();
    let mut second = [0; 257];
    view.read_exact(&mut second).unwrap();
    assert_eq!(second, bytes[17..17 + 257]);
    let events = observer.events();
    assert_eq!(events.len(), 2);
    assert_eq!(events[1].attempt.kind, NativeReadTraceKind::CacheReuse);
    assert_eq!(events[1].attempt.plan_sha256, events[0].attempt.plan_sha256);
    let success = events[1].result.as_ref().unwrap();
    assert_eq!(success.cached_from, Some(events[0].attempt.sequence));
    assert_eq!(success.bytes_read, 0);
    let service = success.service.as_ref().unwrap();
    assert_eq!(service.kind, NativeReadServiceKind::VerifiedCache);
    assert_eq!(service.decoded_bytes, 0);
    assert_eq!(service.stored_bytes, 0);
}

#[test]
fn edited_physical_plan_is_rejected_before_the_reader_can_publish_a_trace() {
    let fixture = Fixture::new();
    let bytes = bytes();
    let source = fixture.source("trace-edited", &bytes, &[]);
    let cancel = AtomicBool::new(false);
    let range = ByteRange::new(0, 4096).unwrap();
    let mut selected = plan_registered_read_operations(
        &fixture.conn,
        fixture.root.path(),
        &source,
        range,
        &cancel,
    )
    .unwrap();
    selected.target_id.push_str("-changed");
    selected.validate().unwrap();
    let error = evidence_access::structure_access::plan_registered_access_with_plan(
        &fixture.conn,
        fixture.root.path(),
        evidence_access::structure_access::RegisteredAccessRequest {
            demand: demand(&source, bytes.len() as u64, &[(0, 4096)], "edited-plan"),
            file_id: None,
        },
        &selected,
        &cancel,
    )
    .err()
    .unwrap();
    let evidence_access::structure_access::TargetAccessError::Io(error) = error else {
        panic!("edited selected plan must return the typed mapping failure")
    };
    assert!(matches!(
        error
            .get_ref()
            .and_then(|cause| cause
                .downcast_ref::<evidence_access::structure_access::RegisteredMappingError>()),
        Some(evidence_access::structure_access::RegisteredMappingError::Changed)
    ));
}

#[test]
fn changed_raw_bytes_record_the_actual_trace_and_reject_the_previous_content_digest() {
    let fixture = Fixture::new();
    let bytes = bytes();
    let source = fixture.source("trace-corrupt", &bytes, &[]);
    let mut actual = bytes.clone();
    actual[..4096].fill(0x7f);
    let mut changed = std::fs::OpenOptions::new()
        .write(true)
        .open(fixture.path("trace-corrupt"))
        .unwrap();
    changed.write_all(&[0x7f; 4096]).unwrap();
    changed.sync_all().unwrap();
    drop(changed);
    let cancel = AtomicBool::new(false);
    let range = ByteRange::new(0, 4096).unwrap();
    let selected = plan_registered_read_operations(
        &fixture.conn,
        fixture.root.path(),
        &source,
        range,
        &cancel,
    )
    .unwrap();
    let access = trace::access(
        &fixture,
        demand(&source, bytes.len() as u64, &[(0, 4096)], "corrupt-trace"),
        &selected,
        &cancel,
    );
    let observer = Arc::new(Observer::new(&fixture, &access));
    let mut view = open_verified_view(access, &cancel).unwrap();
    assert!(view.bind_operation_trace(observer.clone()).unwrap());
    let mut output = [0; 4096];
    view.read_exact(&mut output).unwrap();
    assert_eq!(output, actual[..4096]);
    let events = observer.events();
    assert_eq!(events.len(), 1);
    let result = events[0].result.as_ref().unwrap();
    assert_eq!(result.bytes_read, 4096);
    assert_eq!(result.output_sha256, hex::encode(Sha256::digest(output)));
    let service = result.service.as_ref().unwrap();
    assert_eq!(service.kind, NativeReadServiceKind::Loaded);
    assert_eq!(service.decoded_bytes, bytes.len() as u64);
    assert_eq!(
        service.unit_sha256,
        Some(hex::encode(Sha256::digest(&actual)))
    );
    let batch = source_kernel::source_runtime::verification::VerificationBatch::new(Some(
        support::attempt(),
    ))
    .unwrap();
    let error = evidence_access::structure_access::verify_registered_access_with_plan(
        &fixture.conn,
        fixture.root.path(),
        evidence_access::structure_access::RegisteredAccessRequest {
            demand: demand(&source, bytes.len() as u64, &[(0, 4096)], "corrupt-trace"),
            file_id: None,
        },
        &selected,
        &batch,
        "registered-source/1",
        Some(&hex::encode(Sha256::digest(&bytes[..4096]))),
        false,
        &cancel,
    )
    .unwrap_err();
    assert!(matches!(
        error,
        evidence_access::structure_access::TargetAccessError::Io(error)
            if error.kind() == io::ErrorKind::InvalidData
    ));
}

#[test]
fn actual_e01_checksum_failure_settles_the_physical_service_and_releases_admission() {
    let test = "actual_e01_checksum_failure_settles_the_physical_service_and_releases_admission";
    if isolated_process::run_in_child(test, &[]) {
        return;
    }
    let fixture = Fixture::new();
    let (source, expected, path) = fixture.segmented_e01_source("damaged-segments");
    let stored = std::fs::read(&path).unwrap();
    let payload = stored
        .windows(64)
        .position(|window| window == &expected[..64])
        .unwrap();
    let mut file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.seek(SeekFrom::Start((payload + 64) as u64)).unwrap();
    file.write_all(&[expected[64] ^ 0xff]).unwrap();
    file.sync_all().unwrap();
    drop(file);
    source_kernel::clear_e01_reader_cache();
    let cancel = AtomicBool::new(false);
    let access = evidence_access::structure_access::plan_registered_access(
        &fixture.conn,
        fixture.root.path(),
        evidence_access::structure_access::RegisteredAccessRequest {
            demand: demand(&source, expected.len() as u64, &[(0, 4096)], "damaged-unit"),
            file_id: None,
        },
        &cancel,
    )
    .unwrap();
    let observer = Arc::new(Observer::new(&fixture, &access));
    let mut reader = open_verified_view(access, &cancel).unwrap();
    assert!(reader.bind_operation_trace(observer.clone()).unwrap());
    let before = global_leaf_admission().snapshot();
    let mut bytes = [0xa5; 4096];
    assert!(reader.read_exact(&mut bytes).is_err());
    assert_eq!(bytes, [0; 4096]);
    let stored = reader.read_metrics().stored_bytes;
    assert!(stored > 0);
    let after = global_leaf_admission().snapshot();
    assert_eq!(
        after.completed_service_bytes - before.completed_service_bytes,
        stored as u128
    );
    assert_eq!(after.active, 0);
    assert_eq!(after.callers, 0);
    let events = observer.events();
    assert_eq!(events.len(), 1);
    let failure = events[0].result.as_ref().unwrap_err();
    assert_eq!(failure.bytes_read, 0);
    assert_eq!(failure.kind, io::ErrorKind::InvalidData);
    assert_eq!(failure.service.as_ref().unwrap().stored_bytes, stored);
    assert!(failure.service.as_ref().unwrap().unit_sha256.is_none());
}
