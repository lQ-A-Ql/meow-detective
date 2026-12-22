use super::{ReadWindow, SourceSnapshot, WorkspaceAdmission};
use source_kernel::resources::{ResourcePool, Resources};
use std::{fs::OpenOptions, io::ErrorKind, sync::atomic::AtomicBool};

#[test]
fn physical_read_window_charges_every_member_and_releases_all_on_failure() {
    let root = tempfile::tempdir().unwrap();
    let paths = [
        root.path().join("member-1.raw"),
        root.path().join("member-2.raw"),
    ];
    for path in &paths {
        std::fs::write(path, [42]).unwrap();
    }
    let snapshot = SourceSnapshot::capture(&paths).unwrap();
    let pool = ResourcePool::new(Resources {
        bytes: 8192,
        handles: 2,
        ..Default::default()
    });
    let scope = WorkspaceAdmission(pool.clone());
    let cancel = AtomicBool::new(false);
    let open = |cancel| ReadWindow::open(&snapshot, cancel, Some(&scope));
    let pressure = pool
        .try_acquire(
            Resources {
                handles: 1,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert_eq!(open(&cancel).err().unwrap().kind(), ErrorKind::WouldBlock);
    assert_eq!(pool.snapshot().0.handles, 1);
    drop(pressure);
    let writer = OpenOptions::new().write(true).open(&paths[1]).unwrap();
    assert_eq!(open(&cancel).err().unwrap().raw_os_error(), Some(32));
    assert_eq!(pool.snapshot().0, Resources::default());
    OpenOptions::new().write(true).open(&paths[0]).unwrap();
    drop(writer);

    let held = open(&cancel).unwrap();
    assert_eq!(pool.snapshot().0.handles, 2);
    assert_eq!(pool.snapshot().0.bytes, 8192);
    held.validate(&snapshot).unwrap();
    for path in &paths {
        assert_eq!(
            OpenOptions::new()
                .write(true)
                .open(path)
                .unwrap_err()
                .raw_os_error(),
            Some(32)
        );
    }
    drop(held);
    assert_eq!(pool.snapshot().0, Resources::default());
    assert_eq!(
        open(&AtomicBool::new(true)).err().unwrap().kind(),
        ErrorKind::Interrupted
    );
}
