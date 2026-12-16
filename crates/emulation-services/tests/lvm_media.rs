use domain::DataSourceKind;
use emulation_services::emulation_lvm_view::open_lvm_cow_view;
use evidence_access::datasource_service::{ImageCollectionPlan, LvmDiscoverySource};
use evidence_emulation::{CowDisk, CowDiskConfig, ParentIdentity};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::PathBuf,
    sync::{atomic::AtomicBool, Arc},
};

#[test]
fn native_cross_pv_view_edits_the_same_member_overlays_seen_by_the_guest() {
    let root =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/emulation-lvm-media");
    std::fs::create_dir_all(&root).unwrap();
    let workspace = tempfile::tempdir_in(root).unwrap();
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/lvm-native/shared-ext4");
    let mut sources = Vec::new();
    let mut disks = BTreeMap::new();
    for index in 0..2 {
        let path = workspace.path().join(format!("pv-{index}.raw"));
        std::io::copy(
            &mut flate2::read::GzDecoder::new(
                File::open(fixtures.join(format!("pv-{index}.raw.gz"))).unwrap(),
            ),
            &mut File::create(&path).unwrap(),
        )
        .unwrap();
        let mut input = File::open(&path).unwrap();
        let mut digest = Sha256::new();
        let mut buffer = vec![0; 1024 * 1024];
        loop {
            let count = input.read(&mut buffer).unwrap();
            if count == 0 {
                break;
            }
            digest.update(&buffer[..count]);
        }
        let provider =
            evidence_block::open_block_provider(&path, evidence_block::EvidenceImageKind::Raw)
                .unwrap();
        let identity = ParentIdentity::new(provider.len(), digest.finalize().into()).unwrap();
        let disk = Arc::new(
            CowDisk::create(
                &path.with_extension("cow"),
                provider,
                identity,
                CowDiskConfig::default(),
            )
            .unwrap(),
        );
        disks.insert(path.to_string_lossy().into_owned(), disk);
        sources.push(LvmDiscoverySource::new(path, DataSourceKind::Raw));
    }
    let cancel = AtomicBool::new(false);
    let collection = ImageCollectionPlan::prepare(&sources, &cancel).unwrap();
    let plans =
        evidence_access::storage_pools::discover_volumes_from_collection(&collection, &cancel)
            .unwrap();
    assert_eq!(plans.len(), 1);
    let view = open_lvm_cow_view(&plans[0], &disks).unwrap();
    let position = 63 * 1024 * 1024 - 73;
    let mut original = [0; 257];
    view.read_exact_at(position, &mut original).unwrap();
    let changed = original.map(|byte| byte ^ 0x5a);
    view.write_all_at(position, &changed).unwrap();
    view.flush().unwrap();
    let reopened = open_lvm_cow_view(&plans[0], &disks).unwrap();
    let mut actual = [0; 257];
    reopened.read_exact_at(position, &mut actual).unwrap();
    assert_eq!(actual, changed);
    let mut evidence =
        evidence_access::storage_pools::open_lvm_volume_reader(&plans[0], &cancel).unwrap();
    evidence.seek(SeekFrom::Start(position)).unwrap();
    evidence.read_exact(&mut actual).unwrap();
    assert_eq!(actual, original);
    view.write_all_at(view.len() - 1, &[0x39]).unwrap();
    let mut past_end = [0xa5; 2];
    let error = view
        .read_exact_at(view.len() - 1, &mut past_end)
        .unwrap_err();
    assert!(matches!(
        error,
        evidence_emulation::EmulationError::Io(error)
            if error.kind() == std::io::ErrorKind::UnexpectedEof
    ));
    assert_eq!(past_end, [0; 2]);
    assert!(view.write_all_at(view.len() - 1, &[0; 2]).is_err());
    view.invalidate();
    assert!(disks.values().all(|disk| disk.is_poisoned()));
}
