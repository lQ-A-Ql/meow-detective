use crate::{native, sealed};
#[path = "../support/physical_source.rs"]
mod physical;
#[path = "../support/resource_admission_log.rs"]
mod resource_admission_log;

use std::sync::{atomic::AtomicBool, Arc};

use domain::structure::{ReadOperation, StructureAttemptRef};
use evidence_access::structure_access::{
    plan_registered_read_operations, verify_registered_access_with_plan, RegisteredAccessRequest,
};
use native::NativeDerived;
use sha2::{Digest, Sha256};

#[test]
fn production_sealed_md_and_lv_read_complete_oracles_with_selected_native_continuations() {
    resource_admission_log::init();
    for build in [NativeDerived::md, NativeDerived::lv] {
        let fixture_started = std::time::Instant::now();
        let native = build();
        eprintln!(
            "native fixture kind={:?} elapsed_ms={}",
            native.source.kind,
            fixture_started.elapsed().as_millis()
        );
        let source = native.capture().source;
        let cancel = AtomicBool::new(false);
        let selected = plan_registered_read_operations(
            &native.case.connection,
            native.case.root.path(),
            &source,
            sealed::whole_range(native.size),
            &cancel,
        )
        .unwrap();
        assert_eq!(selected.operations.len(), 1);
        assert!(matches!(
            selected.operations[0].operation,
            ReadOperation::NativeRange { .. }
        ));
        let attempt = StructureAttemptRef {
            attempt_id: uuid::Uuid::new_v4().to_string(),
            owner: "sealed-native-owner".into(),
        };
        let batch = sealed::batch(native.case.root.path(), &attempt);
        let demand = sealed::demand(&source, native.size, &attempt);
        let read = |fresh| {
            verify_registered_access_with_plan(
                &native.case.connection,
                native.case.root.path(),
                RegisteredAccessRequest {
                    demand: demand.clone(),
                    file_id: None,
                },
                &selected,
                &batch,
                "sealed-native-range/1",
                Some(native.expected),
                fresh,
                &cancel,
            )
            .unwrap()
        };
        let started = std::time::Instant::now();
        eprintln!(
            "native read starting source={} bytes={}",
            source.source_id, native.size
        );
        let work = persistence_source::fjall::instrumentation::ProcessMeasurement::start().unwrap();
        let first = read(false);
        let read_ms = started.elapsed().as_millis();
        eprintln!(
            "native read complete elapsed_ms={} counters={:?}",
            read_ms,
            work.snapshot()
        );
        drop(work);
        assert_eq!(first.receipt().output_sha256, native.expected);
        assert_eq!(first.receipt().bytes_verified, native.size);
        assert_eq!(first.receipt().attempt, attempt);
        for parent in &native.parents {
            assert!(first.receipt().dependency_revisions.contains(parent));
        }
        let started = std::time::Instant::now();
        let shared = read(false);
        let shared_ms = started.elapsed().as_millis();
        eprintln!("native receipt reuse elapsed_ms={}", shared_ms);
        assert!(Arc::ptr_eq(&first, &shared));
        assert_eq!(batch.stats().unwrap().verified_bytes, native.size);
        assert_eq!(batch.stats().unwrap().reused_receipts, 1);
        let started = std::time::Instant::now();
        eprintln!(
            "native sealed verification starting events={}",
            first.receipt().native_trace.as_ref().unwrap().event_count
        );
        let counts = sealed::assert_sealed(
            &native.case.connection,
            native.case.root.path(),
            first.receipt(),
            &selected,
        );
        println!(
            "production trace source={} bytes={} read_ms={} shared_ms={} sealed_verify_ms={}",
            source.source_id,
            native.size,
            read_ms,
            shared_ms,
            started.elapsed().as_millis()
        );
        assert!(counts.pages > 1);
        assert!(counts.leaves > 0);
        if native.source.kind == domain::DataSourceKind::MdRaid {
            assert!(counts.selections > 0);
        }
        assert_eq!(counts.logical_leaf_bytes, native.size);
        assert!(counts.expanded_plans.len() > 1);
        assert_eq!(
            counts.expanded_plans.len() as u64 + 1,
            first.receipt().native_trace.as_ref().unwrap().plan_count
        );
    }
}

#[test]
fn production_sealed_raw_and_e01_share_within_batch_and_fresh_reads_reseal_current_bytes() {
    for e01 in [false, true] {
        let fixture = physical::Fixture::new();
        let (source, bytes) = if e01 {
            let (source, bytes, _) = fixture.e01_source("sealed-e01");
            (source, bytes)
        } else {
            let bytes = physical::registered_source::bytes();
            (fixture.source("sealed-raw", &bytes, &[]), bytes)
        };
        let cancel = AtomicBool::new(false);
        let selected = plan_registered_read_operations(
            &fixture.conn,
            fixture.root.path(),
            &source,
            sealed::whole_range(bytes.len() as u64),
            &cancel,
        )
        .unwrap();
        assert!(matches!(
            selected.operations[0].operation,
            ReadOperation::ReadBackingRange { .. }
        ));
        let attempt = StructureAttemptRef {
            attempt_id: uuid::Uuid::new_v4().to_string(),
            owner: "sealed-physical-owner".into(),
        };
        let batch = sealed::batch(fixture.root.path(), &attempt);
        let expected = hex::encode(Sha256::digest(&bytes));
        let demand = sealed::demand(&source, bytes.len() as u64, &attempt);
        let read = |fresh| {
            verify_registered_access_with_plan(
                &fixture.conn,
                fixture.root.path(),
                RegisteredAccessRequest {
                    demand: demand.clone(),
                    file_id: None,
                },
                &selected,
                &batch,
                "sealed-physical-range/1",
                Some(&expected),
                fresh,
                &cancel,
            )
            .unwrap()
        };
        let first = read(false);
        let shared = read(false);
        assert!(Arc::ptr_eq(&first, &shared));
        let counts = sealed::assert_sealed(
            &fixture.conn,
            fixture.root.path(),
            first.receipt(),
            &selected,
        );
        assert_eq!(first.receipt().output_sha256, expected);
        assert_eq!(first.receipt().attempt, attempt);
        assert_eq!(counts.logical_leaf_bytes, bytes.len() as u64);
        assert_eq!(counts.decoded_bytes, bytes.len() as u64);
        assert_eq!(counts.cached_units, 0);
        let fresh = read(true);
        assert!(!Arc::ptr_eq(&first, &fresh));
        assert_ne!(first.receipt().id, fresh.receipt().id);
        assert_ne!(
            first.receipt().native_trace.as_ref().unwrap().trace_id,
            fresh.receipt().native_trace.as_ref().unwrap().trace_id
        );
        assert_eq!(fresh.receipt().output_sha256, expected);
        let fresh_counts = sealed::assert_sealed(
            &fixture.conn,
            fixture.root.path(),
            fresh.receipt(),
            &selected,
        );
        assert_eq!(fresh_counts.decoded_bytes, bytes.len() as u64);
        assert_eq!(fresh_counts.cached_units, 0);
        assert_eq!(
            batch.stats().unwrap().verified_bytes,
            2 * bytes.len() as u64
        );
        assert_eq!(batch.stats().unwrap().reused_receipts, 1);
        sealed::assert_sealed(
            &fixture.conn,
            fixture.root.path(),
            first.receipt(),
            &selected,
        );
        fixture.revise(&source);
        assert!(verify_registered_access_with_plan(
            &fixture.conn,
            fixture.root.path(),
            RegisteredAccessRequest {
                demand,
                file_id: None,
            },
            &selected,
            &batch,
            "sealed-physical-range/1",
            Some(&expected),
            true,
            &cancel,
        )
        .is_err());
    }
}
