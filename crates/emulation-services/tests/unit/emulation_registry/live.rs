use super::super::{EmulationRegistry, EmulationState};
use crate::tests::emulation_registered_source::RegisteredSource;
use std::io::Read;

struct ReleaseSession<'a> {
    registry: &'a EmulationRegistry,
    session: String,
}

impl Drop for ReleaseSession<'_> {
    fn drop(&mut self) {
        if let Err(error) = self.registry.release(&self.session) {
            eprintln!("VMware validation cleanup failed: {error}");
        }
    }
}

#[test]
#[ignore = "requires Windows, Dokan, VMware Workstation, and an elevated host session"]
fn registered_raw_session_prepares_starts_reads_and_releases_real_vmware() {
    let mut original = vec![0u8; 4 * 1024 * 1024];
    // A BIOS boot sector must execute valid guest code. An empty sector with
    // just a signature can leave VIX waiting on the firmware's no-OS prompt.
    // STI, HLT, JMP back to HLT keeps the synthetic guest idle until power-off.
    original[..4].copy_from_slice(&[0xfb, 0xf4, 0xeb, 0xfd]);
    original[510..512].copy_from_slice(&[0x55, 0xaa]);
    let fixture = RegisteredSource::new(&original);
    let registry = EmulationRegistry::default();
    let mut connection =
        persistence_sqlite::CaseReadSession::open(&fixture.active.db_path()).unwrap();
    let prepared = registry
        .prepare_session(
            &mut connection,
            &fixture.active.case_root,
            &fixture.active.meta.id,
            &fixture.source.id,
            None,
            Default::default(),
        )
        .unwrap();
    let cleanup = ReleaseSession {
        registry: &registry,
        session: prepared.session_id.clone(),
    };
    assert_eq!(prepared.state, EmulationState::DescriptorReady);
    let (workspace, vmx, extent) = {
        let entries = registry.entries.lock().unwrap();
        let entry = entries.get(&prepared.session_id).unwrap();
        (
            entry.workspace.root().to_path_buf(),
            entry.workspace.vmx_path().to_path_buf(),
            entry.workspace.mount_point().join("disk.raw"),
        )
    };
    let mut bytes = [0u8; 512];
    std::fs::File::open(&extent)
        .unwrap()
        .read_exact(&mut bytes)
        .unwrap();
    assert_eq!(&bytes, &original[..512]);
    assert_eq!(
        registry.launch(&prepared.session_id).unwrap().state,
        EmulationState::Running
    );
    std::thread::sleep(std::time::Duration::from_secs(2));
    assert!(super::super::vmware::is_vmx_running(&vmx).unwrap());
    let log = std::fs::read_to_string(workspace.join("vmware.log")).unwrap();
    assert!(
        log.contains("disk.vmdk"),
        "VMware must open the prepared evidence disk"
    );
    assert!(!log.contains("No operating system was found"));
    assert_eq!(
        registry.release(&prepared.session_id).unwrap().state,
        EmulationState::Released
    );
    assert!(!super::super::vmware::is_vmx_running(&vmx).unwrap());
    assert!(!workspace.exists());
    assert_eq!(
        std::fs::read(&fixture.source.source_path).unwrap(),
        original
    );
    drop(cleanup);
}
