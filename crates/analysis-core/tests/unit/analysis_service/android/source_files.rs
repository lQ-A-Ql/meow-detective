use super::*;
use domain::{DataSourceId, EntryType, FileEntryId};
crate::native_source_test_support!();

fn entry(id: &str, path: &str) -> FileEntry {
    FileEntry {
        id: FileEntryId(id.into()),
        data_source_id: DataSourceId("android-inputs".into()),
        parent_id: None,
        name: path.rsplit('/').next().unwrap().into(),
        path: path.into(),
        entry_type: EntryType::File,
        size: Some(32),
        ext: None,
        deleted: false,
        hidden: false,
        system: false,
        read_only: true,
        archive: false,
        encrypted: false,
        unix_mode: None,
        created_at: None,
        modified_at: None,
        accessed_at: None,
        changed_at: None,
        hash_sha256: None,
    }
}

#[test]
fn input_selection_reuses_catalog_and_preserves_suffix_priority_and_shortest_path() {
    let fixture = test_support::NativeSourceFixture::new("android-inputs", "android-inputs");
    fixture.insert_files(&[
        entry("a-long", "[P0]/long/data/system/packages.xml"),
        entry("b-short", "[P0]\\DATA\\SYSTEM\\PACKAGES.XML"),
        entry("c-short", "[P1]/data/system/packages.xml"),
        entry("d-fallback", "system/packages.xml"),
        entry("e-build", "SYSTEM/BUILD.PROP"),
    ]);
    fixture.seal();
    let _store = persistence_source::runtime::require_source_store(&fixture.connection).unwrap();
    persistence_source::fjall::instrumentation::enable();
    persistence_source::fjall::instrumentation::reset();
    let files = SourceFiles::load(&fixture.connection).unwrap();
    for _ in 0..3 {
        let chosen = files
            .find_first_candidate(&["data/system/packages.xml", "system/packages.xml"])
            .unwrap();
        assert_eq!(chosen.id.0, "b-short");
        assert_eq!(
            files
                .find_first_candidate(&["system/build.prop"])
                .unwrap()
                .id
                .0,
            "e-build"
        );
        assert!(files.find_first_candidate(&["missing"]).is_none());
    }
    let counters = persistence_source::fjall::instrumentation::snapshot();
    assert_eq!(counters.scan_entries, 5, "{counters:?}");
}
