use containers_bolt::{read_bolt, read_bolt_file, BoltReadOptions};
use std::{
    fs::File,
    io::{Seek, SeekFrom},
    path::Path,
};

fn options() -> BoltReadOptions {
    BoltReadOptions {
        prefix: Vec::new(),
        record_keys: Vec::new(),
        value_keys: vec![b"foo".to_vec()],
        parent_depth: None,
        bucket_parent_depth: None,
        parent_suffix: Vec::new(),
        include_buckets: true,
        max_file_bytes: 1024 * 1024,
        max_entries: 4096,
        max_depth: 32,
        max_output_bytes: 1024 * 1024,
    }
}

fn fixture() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/go-bbolt.db")
}

#[test]
fn opened_file_uses_the_same_decoder_and_resets_the_file_position() {
    let expected = read_bolt(&fixture(), &options()).unwrap();
    let mut file = File::open(fixture()).unwrap();
    file.seek(SeekFrom::End(0)).unwrap();
    let actual = read_bolt_file(file, &options()).unwrap();
    assert_eq!(actual, expected);
    assert_eq!(actual.metadata.txid, 3);
}

#[cfg(unix)]
#[test]
fn replacing_a_path_does_not_replace_the_owned_database_input() {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/bolt-opened-file");
    std::fs::create_dir_all(&workspace).unwrap();
    let directory = tempfile::tempdir_in(workspace).unwrap();
    let original = directory.path().join("input.db");
    let replacement = directory.path().join("replacement.db");
    let bytes = std::fs::read(fixture()).unwrap();
    std::fs::write(&original, &bytes).unwrap();
    let input = File::open(&original).unwrap();
    let expected = read_bolt(&original, &options()).unwrap();
    let mut other = bytes;
    other[4096 + 72] ^= 1;
    std::fs::write(&replacement, &other).unwrap();
    std::fs::rename(&replacement, &original).unwrap();
    let actual = read_bolt_file(input, &options()).unwrap();
    assert_eq!(actual, expected);
    assert_eq!(actual.metadata.txid, 3);
    let changed = read_bolt(&original, &options()).unwrap();
    assert_eq!(changed.metadata.txid, 2);
    assert_eq!(
        changed
            .entries
            .iter()
            .find(|entry| entry.key == b"foo")
            .unwrap()
            .value
            .as_deref(),
        Some(b"old-value".as_slice()),
    );
}

#[test]
fn handle_opening_exposes_its_owned_input_without_a_path() {
    use bbolt_rs::{Bolt, DbApi, DbPath, TxApi};
    let database = Bolt::open_ro_file(File::open(fixture()).unwrap()).unwrap();
    assert_eq!(database.path(), &DbPath::OpenFile);
    assert!(database.path().file_path().is_none());
    let transaction = database.begin().unwrap();
    assert_eq!(transaction.id().0, 3);
}
