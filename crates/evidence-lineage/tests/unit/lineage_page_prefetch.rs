use super::*;

fn cursor() -> LineagePageCursor {
    LineagePageCursor {
        index: 1,
        page_blake3: String::new(),
    }
}

#[test]
fn panicked_prefetch_fails_on_finish_without_panicking_on_drop() {
    let prefetch = || PagePrefetch {
        cursor: cursor(),
        cancel: Arc::new(AtomicBool::new(false)),
        worker: Some(std::thread::spawn(|| {
            panic!("intentional prefetch failure")
        })),
    };
    assert!(matches!(
        prefetch().finish(&cursor(), &AtomicBool::new(false)),
        Err(LineagePublicationError::PrefetchPanicked)
    ));
    drop(prefetch());
}

#[test]
fn dropping_prefetch_cancels_and_releases_worker_budget() {
    use source_kernel::resources::ResourcePool;
    let request = Resources {
        cpu: 1,
        workers: 1,
        ..Default::default()
    };
    let pool = ResourcePool::new(request);
    let permit = pool.try_acquire(request, None).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let thread_cancel = cancel.clone();
    let worker = std::thread::spawn(move || {
        let _permit = permit;
        while !thread_cancel.load(Ordering::Acquire) {
            std::thread::yield_now();
        }
        Err(ResourceError::Cancelled.into())
    });
    let prefetch = PagePrefetch {
        cursor: cursor(),
        cancel: cancel.clone(),
        worker: Some(worker),
    };
    drop(prefetch);
    assert!(cancel.load(Ordering::Acquire));
    assert_eq!(pool.snapshot().0, Resources::default());
}
