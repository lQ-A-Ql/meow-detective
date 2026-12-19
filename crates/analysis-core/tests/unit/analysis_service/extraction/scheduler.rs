use super::gate::ExtractionGate;
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

crate::native_source_test_support!();

impl RetainedResult for usize {
    fn retained_bytes(&self) -> usize {
        1
    }
}
#[test]
fn bounded_scheduler_runs_work_in_parallel_and_applies_in_input_order() {
    let active = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let prepared_thread = std::thread::current().id();
    let applied = Mutex::new(Vec::new());
    let active_for_work = Arc::clone(&active);
    let peak_for_work = Arc::clone(&peak);

    run_bounded_ordered(
        0usize..12,
        ExtractionSchedulingPolicy {
            worker_count: 3,
            max_in_flight_items: 3,
            max_in_flight_bytes: 3,
        },
        &mut (),
        || Ok(()),
        |error| error.to_string(),
        |_| 1,
        |_, value| {
            assert_eq!(std::thread::current().id(), prepared_thread);
            Ok::<_, String>(PreparedWork::Parallel {
                input: value,
                weight_bytes: 1,
            })
        },
        move |value| {
            let current = active_for_work.fetch_add(1, Ordering::SeqCst) + 1;
            peak_for_work.fetch_max(current, Ordering::SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(
                ((12 - value) % 3 + 1) as u64 * 4,
            ));
            active_for_work.fetch_sub(1, Ordering::SeqCst);
            value
        },
        |_, value| {
            applied.lock().expect("applied lock").push(value);
            Ok(())
        },
        |sequence, message| Some(format!("worker {sequence}: {message}")),
        |_| {},
    )
    .expect("run bounded scheduler");

    assert_eq!(
        *applied.lock().expect("applied lock"),
        (0usize..12).collect::<Vec<_>>()
    );
    assert!(peak.load(Ordering::SeqCst) > 1);
    assert!(peak.load(Ordering::SeqCst) <= 3);
}

#[test]
fn scheduler_drains_before_staging_when_only_one_payload_fits_the_root() {
    use source_kernel::resources::{ResourcePool, Resources};
    let policy = ExtractionSchedulingPolicy {
        worker_count: 2,
        max_in_flight_items: 2,
        max_in_flight_bytes: 8192,
    };
    let root = ResourcePool::new(Resources {
        bytes: (bookkeeping_bytes::<usize, usize>(policy) + 1024 + 4096) as u64,
        ..Resources::default()
    });
    let _scope = root.enter();
    let mut applied = Vec::new();
    run_bounded_ordered(
        [0, 1],
        policy,
        &mut applied,
        || Ok(()),
        |error| error.to_string(),
        |_| 4096,
        |applied, value| {
            assert_eq!(
                applied.len(),
                value,
                "must drain before preparing next input"
            );
            Ok(PreparedWork::Parallel {
                input: value,
                weight_bytes: 4096,
            })
        },
        |value| value,
        |applied, value| {
            applied.push(value);
            Ok(())
        },
        |_, message| Some(message),
        |_| {},
    )
    .unwrap();
    assert_eq!(applied, [0, 1]);
    assert_eq!(root.snapshot().0.bytes, 0);
}

#[test]
fn oversized_estimate_is_rejected_before_preparation() {
    let preparations = AtomicUsize::new(0);
    let result = run_bounded_ordered(
        [129usize],
        ExtractionSchedulingPolicy {
            worker_count: 1,
            max_in_flight_items: 1,
            max_in_flight_bytes: 128,
        },
        &mut (),
        || Ok(()),
        |error| error.to_string(),
        |size| *size,
        |_, size| {
            preparations.fetch_add(1, Ordering::Relaxed);
            Ok(PreparedWork::Parallel {
                input: size,
                weight_bytes: size,
            })
        },
        |size| size,
        |_, _| Ok(()),
        |_, message| Some(message),
        |_| {},
    );
    assert!(result
        .unwrap_err()
        .contains("exceeding the 128 byte input budget"));
    assert_eq!(preparations.load(Ordering::Relaxed), 0);
}

#[test]
fn oversized_work_can_be_skipped_without_reordering_remaining_inputs() {
    let mut applied = Vec::new();
    let skipped = Mutex::new(Vec::new());
    run_bounded_ordered(
        [1usize, 129, 2],
        ExtractionSchedulingPolicy {
            worker_count: 1,
            max_in_flight_items: 1,
            max_in_flight_bytes: 128,
        },
        &mut applied,
        || Ok(()),
        |error| error.to_string(),
        |size| *size,
        |_, size| {
            Ok::<_, String>(PreparedWork::Parallel {
                input: size,
                weight_bytes: size,
            })
        },
        |size| size,
        |applied, size| {
            applied.push(size);
            Ok(())
        },
        |sequence, _| {
            skipped.lock().unwrap().push(sequence);
            None
        },
        |_| {},
    )
    .unwrap();
    assert_eq!(applied, [1, 2]);
    assert_eq!(*skipped.lock().unwrap(), [1]);
}

#[test]
fn scheduling_policy_throttles_workers_at_the_memory_soft_limit() {
    let cpu_bound = source_kernel::resources::default_cpu_budget().min(6);
    let normal = ExtractionSchedulingPolicy::for_runtime(6, 384, 1536);
    assert_eq!(normal.worker_count, cpu_bound);
    assert_eq!(normal.max_in_flight_items, cpu_bound);
    assert_eq!(normal.max_in_flight_bytes, DEFAULT_MAX_IN_FLIGHT_BYTES);

    let pressure = ExtractionSchedulingPolicy::for_runtime(6, 768, 1536);
    assert_eq!(pressure.worker_count, cpu_bound.min(4));
    assert_eq!(pressure.max_in_flight_items, cpu_bound.min(4));

    let constrained = ExtractionSchedulingPolicy::for_runtime(6, 1152, 1536);
    assert_eq!(constrained.worker_count, cpu_bound.min(2));
    assert_eq!(constrained.max_in_flight_items, cpu_bound.min(2));

    let throttled = ExtractionSchedulingPolicy::for_runtime(6, 1536, 1536);
    assert_eq!(throttled.worker_count, 1);
    assert_eq!(throttled.max_in_flight_items, 1);
    assert_eq!(throttled.max_in_flight_bytes, THROTTLED_MAX_IN_FLIGHT_BYTES);
}

#[test]
fn scheduler_turns_worker_panics_into_typed_errors() {
    let error = run_bounded_ordered(
        [7usize],
        ExtractionSchedulingPolicy {
            worker_count: 1,
            max_in_flight_items: 1,
            max_in_flight_bytes: 1,
        },
        &mut (),
        || Ok(()),
        |error| error.to_string(),
        |_| 1,
        |_, value| {
            Ok::<_, String>(PreparedWork::Parallel {
                input: value,
                weight_bytes: 1,
            })
        },
        |_| -> usize { panic!("injected parser panic") },
        |_, _| Ok(()),
        |sequence, message| Some(format!("worker {sequence}: {message}")),
        |_| {},
    )
    .expect_err("worker panic must become an error");

    assert!(error.contains("worker 0"));
    assert!(error.contains("injected parser panic"));
}

#[test]
fn scheduler_degrades_worker_panics_into_skipped_candidates() {
    let diagnostics = Mutex::new(Vec::new());
    let applied = Mutex::new(Vec::new());

    run_bounded_ordered(
        0usize..6,
        ExtractionSchedulingPolicy {
            worker_count: 2,
            max_in_flight_items: 2,
            max_in_flight_bytes: 2,
        },
        &mut (),
        || Ok(()),
        |error| error.to_string(),
        |_| 1,
        |_, value| {
            Ok::<_, String>(PreparedWork::Parallel {
                input: value,
                weight_bytes: 1,
            })
        },
        |value| -> usize {
            if value == 2 {
                panic!("injected parser panic");
            }
            value
        },
        |_, value| {
            applied.lock().expect("applied lock").push(value);
            Ok(())
        },
        |sequence, message| {
            diagnostics
                .lock()
                .expect("diagnostics lock")
                .push(format!("candidate {sequence}: {message}"));
            None::<String>
        },
        |_| {},
    )
    .expect("a degraded run must succeed despite the panicking candidate");

    assert_eq!(
        *applied.lock().expect("applied lock"),
        vec![0, 1, 3, 4, 5],
        "the panicked candidate yields no output but the ordered merge continues"
    );
    let diagnostics = diagnostics.lock().expect("diagnostics lock");
    assert_eq!(diagnostics.len(), 1);
    assert!(diagnostics[0].contains("candidate 2"));
    assert!(diagnostics[0].contains("injected parser panic"));
}

#[test]
fn scheduler_applies_ready_results_past_a_degraded_panic() {
    let applied = Mutex::new(Vec::new());

    run_bounded_ordered(
        0usize..4,
        ExtractionSchedulingPolicy {
            worker_count: 1,
            max_in_flight_items: 4,
            max_in_flight_bytes: 4,
        },
        &mut (),
        || Ok(()),
        |error| error.to_string(),
        |_| 1,
        |_, value| {
            if value % 2 == 0 {
                return Ok::<_, String>(PreparedWork::Ready(value));
            }
            Ok(PreparedWork::Parallel {
                input: value,
                weight_bytes: 1,
            })
        },
        |value| -> usize {
            if value == 1 {
                panic!("injected parser panic");
            }
            value
        },
        |_, value| {
            applied.lock().expect("applied lock").push(value);
            Ok(())
        },
        |_, _| None::<String>,
        |_| {},
    )
    .expect("degraded run must succeed");

    assert_eq!(
        *applied.lock().expect("applied lock"),
        vec![0, 2, 3],
        "ready results after the skipped sequence must still be applied in order"
    );
}

#[test]
fn extraction_gate_serializes_data_source_runs() {
    let gate = Arc::new(ExtractionGate::new());
    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let first = gate
        .acquire(&cancel, |_| {})
        .expect("first extraction should acquire the gate");
    let entered = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let gate_for_thread = Arc::clone(&gate);
    let cancel_for_thread = Arc::clone(&cancel);
    let entered_for_thread = Arc::clone(&entered);
    let waiter = std::thread::spawn(move || {
        let guard = gate_for_thread
            .acquire(&cancel_for_thread, |_| {})
            .expect("second extraction should acquire after the first finishes");
        entered_for_thread.store(true, Ordering::SeqCst);
        drop(guard);
    });

    std::thread::sleep(std::time::Duration::from_millis(40));
    assert!(!entered.load(Ordering::SeqCst));
    drop(first);
    waiter.join().expect("gate waiter should finish");
    assert!(entered.load(Ordering::SeqCst));
}

#[test]
fn source_gates_share_the_source_owner_and_allow_independent_sources() {
    let first = test_support::NativeSourceFixture::new("first", "case");
    let second = test_support::NativeSourceFixture::new("second", "case");
    let first_gate = source_extraction_gate(&first.connection, "case").unwrap();
    let same_gate = source_extraction_gate(&first.connection, "case").unwrap();
    let second_gate = source_extraction_gate(&second.connection, "case").unwrap();
    assert!(Arc::ptr_eq(&first_gate, &same_gate));
    assert!(!Arc::ptr_eq(&first_gate, &second_gate));
    let cancel = AtomicBool::new(false);
    let _first = first_gate.acquire(&cancel, |_| {}).unwrap();
    let _second = second_gate.acquire(&cancel, |_| {}).unwrap();
}

impl RetainedResult for Vec<u8> {
    fn retained_bytes(&self) -> usize {
        self.capacity()
    }
}

#[test]
fn slow_first_and_many_ready_results_share_a_finite_sequence_window() {
    let mut applied = Vec::new();
    run_bounded_ordered(
        0usize..20_003,
        ExtractionSchedulingPolicy {
            worker_count: 2,
            max_in_flight_items: 3,
            max_in_flight_bytes: 3,
        },
        &mut applied,
        || Ok(()),
        |error| error.to_string(),
        |_| 1,
        |_, value| {
            Ok::<_, String>(if value == 0 {
                PreparedWork::Parallel {
                    input: value,
                    weight_bytes: 1,
                }
            } else {
                PreparedWork::Ready(value)
            })
        },
        |value| {
            std::thread::sleep(std::time::Duration::from_millis(35));
            value
        },
        |values, value| {
            values.push(value);
            Ok(())
        },
        |_, reason| Some(reason),
        |snapshot| {
            assert!(snapshot.outstanding_items <= 3);
            assert!(snapshot.pending_items <= 3);
            assert!(snapshot.retained_bytes <= 3);
        },
    )
    .unwrap();
    assert_eq!(applied, (0usize..20_003).collect::<Vec<_>>());
}

#[test]
fn prepared_input_is_charged_during_second_capacity_wait() {
    use source_kernel::resources::{ResourcePool, Resources};
    let pool = ResourcePool::new(Resources {
        bytes: 64 * 1024,
        ..Resources::default()
    });
    let _scope = pool.enter();
    let mut applied = Vec::new();
    let mut saw_prepared_wait = false;
    run_bounded_ordered(
        [1usize, 2],
        ExtractionSchedulingPolicy {
            worker_count: 1,
            max_in_flight_items: 2,
            max_in_flight_bytes: 8192,
        },
        &mut applied,
        || Ok(()),
        |error| error.to_string(),
        |_| 1,
        |_, value| {
            let mut bytes = Vec::with_capacity(2048);
            bytes.push(value as u8);
            Ok::<_, String>(PreparedWork::Parallel {
                input: bytes,
                weight_bytes: 1,
            })
        },
        |bytes: Vec<u8>| {
            std::thread::sleep(std::time::Duration::from_millis(30));
            bytes
        },
        |values, bytes| {
            values.push(bytes[0]);
            Ok(())
        },
        |_, reason| Some(reason),
        |snapshot| {
            if snapshot.submitted == 2 && snapshot.completed == 1 {
                // The second prepared Vec is not submitted to a worker yet.
                assert_eq!(snapshot.retained_bytes, 2048);
                assert!(pool.snapshot().0.bytes >= 2048);
                saw_prepared_wait = true;
            }
        },
    )
    .unwrap();
    assert!(saw_prepared_wait);
    assert_eq!(applied, [1, 2]);
    assert_eq!(pool.snapshot().0.bytes, 0);
}

#[test]
fn actual_result_capacity_cannot_escape_the_byte_limit() {
    let result = run_bounded_ordered(
        [0usize],
        ExtractionSchedulingPolicy {
            worker_count: 1,
            max_in_flight_items: 1,
            max_in_flight_bytes: 64,
        },
        &mut (),
        || Ok(()),
        |error| error.to_string(),
        |_| 1,
        |_, value| {
            Ok::<_, String>(PreparedWork::Parallel {
                input: value,
                weight_bytes: 1,
            })
        },
        |_| Vec::<u8>::with_capacity(4096),
        |_, _| Ok(()),
        |_, reason| Some(reason),
        |_| {},
    );
    assert!(result.unwrap_err().contains("resource limit"));
}

#[test]
fn concurrent_growth_retries_once_without_replaying_published_output() {
    use crate::analysis_service::AnalysisServiceError;
    use source_kernel::resources::{ResourcePool, Resources};

    let pool = ResourcePool::new(Resources {
        bytes: 32 * 1024,
        ..Resources::default()
    });
    let _scope = pool.enter();
    let barrier = std::sync::Barrier::new(2);
    let mut attempts = Vec::new();
    let mut published = Vec::new();
    retry_payload_contention(Some(2), &AtomicBool::new(false), |workers| {
        assert_eq!(
            pool.snapshot().0.bytes,
            0,
            "leases from prior attempt survived"
        );
        let workers = workers.unwrap();
        attempts.push(workers);
        let mut staged = Vec::new();
        run_bounded_ordered(
            [1usize, 2],
            ExtractionSchedulingPolicy {
                worker_count: workers,
                max_in_flight_items: workers,
                max_in_flight_bytes: 100,
            },
            &mut staged,
            || Ok(()),
            |error| AnalysisServiceError::Io(error.into_io()),
            |_| 8,
            |_, input| {
                Ok(PreparedWork::Parallel {
                    input,
                    weight_bytes: 8,
                })
            },
            |input| {
                if workers > 1 {
                    barrier.wait();
                }
                vec![input as u8; 96]
            },
            |staged, bytes| {
                staged.push(bytes[0]);
                Ok(())
            },
            |_, reason| Some(AnalysisServiceError::Extraction(reason)),
            |snapshot| assert!(snapshot.retained_bytes <= 100),
        )?;
        // Like the real generation, only a complete attempt is published.
        published = staged;
        Ok(())
    })
    .unwrap();
    assert_eq!(attempts, [2, 1]);
    assert_eq!(published, [1, 2]);
    assert_eq!(pool.snapshot().0.bytes, 0);
}

#[test]
fn only_local_window_contention_can_restart_an_attempt() {
    use crate::analysis_service::AnalysisServiceError;
    use source_kernel::resources::ResourceError;

    let cancel = AtomicBool::new(false);
    let mut calls = 0;
    let result: Result<(), _> = retry_payload_contention(Some(4), &cancel, |_| {
        calls += 1;
        Err(AnalysisServiceError::Io(ResourceError::Busy.into_io()))
    });
    assert!(result.is_err());
    assert_eq!(calls, 1);

    let result: Result<(), _> = retry_payload_contention(Some(4), &cancel, |_| {
        calls += 1;
        cancel.store(true, Ordering::Release);
        Err(AnalysisServiceError::Io(
            PayloadAdmissionError::WindowFull.into_io(),
        ))
    });
    assert!(matches!(result, Err(AnalysisServiceError::Cancelled)));
    assert_eq!(calls, 2);
}

#[test]
fn cancellation_during_a_full_window_closes_channels_and_joins_workers() {
    let cancel = AtomicBool::new(false);
    let active = AtomicUsize::new(0);
    let result = std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(30));
            cancel.store(true, Ordering::Release);
        });
        run_bounded_ordered(
            0usize..100,
            ExtractionSchedulingPolicy {
                worker_count: 2,
                max_in_flight_items: 2,
                max_in_flight_bytes: 2,
            },
            &mut (),
            || {
                if cancel.load(Ordering::Acquire) {
                    Err("cancelled".to_string())
                } else {
                    Ok(())
                }
            },
            |error| error.to_string(),
            |_| 1,
            |_, value| {
                Ok::<_, String>(PreparedWork::Parallel {
                    input: value,
                    weight_bytes: 1,
                })
            },
            |value| {
                active.fetch_add(1, Ordering::SeqCst);
                while !cancel.load(Ordering::Acquire) {
                    std::thread::yield_now();
                }
                active.fetch_sub(1, Ordering::SeqCst);
                value
            },
            |_, _| Ok(()),
            |_, reason| Some(reason),
            |_| {},
        )
    });
    assert_eq!(result, Err("cancelled".into()));
    assert_eq!(active.load(Ordering::SeqCst), 0);
}

#[test]
fn apply_panic_still_stops_and_joins_workers() {
    let active = AtomicUsize::new(0);
    let result = catch_unwind(AssertUnwindSafe(|| {
        run_bounded_ordered(
            0usize..50,
            ExtractionSchedulingPolicy {
                worker_count: 3,
                max_in_flight_items: 3,
                max_in_flight_bytes: 3,
            },
            &mut (),
            || Ok(()),
            |error| error.to_string(),
            |_| 1,
            |_, value| {
                Ok::<_, String>(PreparedWork::Parallel {
                    input: value,
                    weight_bytes: 1,
                })
            },
            |value| {
                active.fetch_add(1, Ordering::SeqCst);
                std::thread::sleep(std::time::Duration::from_millis(5));
                active.fetch_sub(1, Ordering::SeqCst);
                value
            },
            |_, _| -> Result<(), String> { panic!("injected apply panic") },
            |_, reason| Some(reason),
            |_| {},
        )
    }));
    assert!(result.is_err());
    assert_eq!(active.load(Ordering::SeqCst), 0);
}

#[test]
fn gate_callback_runs_unlocked_and_release_notifies_waiter() {
    let gate = ExtractionGate::new();
    let cancel = AtomicBool::new(false);
    let mut first = Some(gate.acquire(&cancel, |_| {}).unwrap());
    // Dropping the owner from the callback would deadlock if callback held
    // the predicate lock. The waiter must then recheck rather than lose wakeup.
    let second = gate.acquire(&cancel, |_| drop(first.take())).unwrap();
    drop(second);
    assert!(first.is_none());
}

#[test]
fn gate_waiter_rechecks_raw_cancellation_without_a_notification() {
    let gate = ExtractionGate::new();
    let cancel = AtomicBool::new(false);
    let owner = gate.acquire(&cancel, |_| {}).unwrap();
    let result = std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(10));
            cancel.store(true, Ordering::Release);
        });
        gate.acquire(&cancel, |_| {})
    });
    assert!(matches!(
        result,
        Err(crate::analysis_service::error::AnalysisServiceError::Cancelled)
    ));
    drop(owner);
}

#[test]
fn a_payload_transfers_one_root_charge_through_worker_and_apply() {
    use source_kernel::resources::{ResourcePool, Resources};
    let pool = ResourcePool::new(Resources {
        bytes: 32 * 1024,
        ..Resources::default()
    });
    let _scope = pool.enter();
    run_bounded_ordered(
        [0usize],
        ExtractionSchedulingPolicy {
            worker_count: 1,
            max_in_flight_items: 1,
            max_in_flight_bytes: 8192,
        },
        &mut (),
        || Ok(()),
        |error| error.to_string(),
        |_| 4096,
        |_, _| {
            Ok::<_, String>(PreparedWork::Parallel {
                input: Vec::<u8>::with_capacity(4096),
                weight_bytes: 4096,
            })
        },
        |bytes| {
            assert_eq!(
                pool.snapshot().0.bytes,
                (4096
                    + 1024
                    + bookkeeping_bytes::<Vec<u8>, Vec<u8>>(ExtractionSchedulingPolicy {
                        worker_count: 1,
                        max_in_flight_items: 1,
                        max_in_flight_bytes: 8192,
                    })) as u64
            );
            bytes
        },
        |_, _| {
            assert_eq!(
                pool.snapshot().0.bytes,
                (4096
                    + 1024
                    + bookkeeping_bytes::<Vec<u8>, Vec<u8>>(ExtractionSchedulingPolicy {
                        worker_count: 1,
                        max_in_flight_items: 1,
                        max_in_flight_bytes: 8192,
                    })) as u64
            );
            Ok(())
        },
        |_, reason| Some(reason),
        |_| {},
    )
    .unwrap();
    assert_eq!(pool.snapshot().0.bytes, 0);
}

#[test]
fn closing_a_full_result_channel_releases_worker_payloads() {
    use source_kernel::resources::{ResourcePool, Resources};
    let pool = ResourcePool::new(Resources {
        bytes: 8192,
        ..Resources::default()
    });
    let budget = PayloadBudget::new(pool.clone(), 8);
    let (tasks, task_rx) = crossbeam_channel::bounded(2);
    let (results, result_rx) = crossbeam_channel::bounded(1);
    for sequence in 0..2 {
        assert!(tasks
            .send(WorkerTask {
                sequence,
                input: sequence,
                lease: budget.acquire(1).unwrap(),
            })
            .is_ok());
    }
    let (produced, production) = crossbeam_channel::bounded(2);
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let stop = &stop;
        let work = |value| {
            produced.send(()).unwrap();
            value
        };
        let worker = scope.spawn(move || worker_loop(task_rx, results, stop, &work));
        production.recv().unwrap();
        production.recv().unwrap();
        // One result fills the queue and the second sender is at its bounded
        // send edge. Closing the consumer must release both payload leases.
        drop(result_rx);
        drop(tasks);
        worker.join().unwrap();
    });
    assert_eq!(pool.snapshot().0.bytes, 0);
}
