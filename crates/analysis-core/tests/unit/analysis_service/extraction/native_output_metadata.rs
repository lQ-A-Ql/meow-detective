use std::path::PathBuf;

use persistence_source::store::PersistMode;
use persistence_source::test_fixtures::encode_key;
use persistence_source::test_fixtures::KeyPart;
use persistence_source::test_fixtures::KeyspaceName;

use super::*;

fn workspace() -> tempfile::TempDir {
    let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.codex-tmp/encapsulation-implementation/analysis-metadata");
    std::fs::create_dir_all(&parent).unwrap();
    tempfile::tempdir_in(parent).unwrap()
}

fn key(family: &str) -> Vec<u8> {
    encode_key(family, &[KeyPart::Text("source".into())]).unwrap()
}

fn put(store: &SourceStore, family: &str, value: &[u8]) {
    store
        .write_raw(
            KeyspaceName::Meta,
            key(family),
            value.into(),
            PersistMode::Buffer,
        )
        .unwrap();
}

#[test]
fn metadata_composition_keeps_confirmed_analysis_and_current_independent_publications() {
    let workspace = workspace();
    let target = SourceStore::open(workspace.path().join("baseline"), Default::default()).unwrap();
    let current = SourceStore::open(workspace.path().join("current"), Default::default()).unwrap();
    for store in [&target, &current] {
        put(store, "projection", b"same published catalog");
    }
    for (family, value) in [
        ("artifact.count", b"confirmed artifacts".as_slice()),
        ("timeline.meta", b"confirmed timeline"),
        ("report-summary", b"confirmed summary"),
        ("search", b"previous index"),
        ("partition.runtime", b"previous runtime"),
        ("observation_detail", b"retired observation"),
    ] {
        put(&target, family, value);
    }
    for (family, value) in [
        ("artifact.count", b"unconfirmed artifacts".as_slice()),
        ("timeline.meta", b"unconfirmed timeline"),
        ("report-summary", b"unconfirmed summary"),
        ("search", b"current index"),
        ("partition.runtime", b"current runtime"),
        ("analysis.result", b"current immutable receipt"),
    ] {
        put(&current, family, value);
    }
    let retained = target.database().read_snapshot();
    let published = current.database().read_snapshot();
    let cancel = AtomicBool::new(false);
    merge_retained(&target, &retained, &published, &cancel).unwrap();
    merge_new(&target, &retained, &published, &cancel).unwrap();
    let composed = target.database().read_snapshot();
    for family in [
        "artifact.count",
        "timeline.meta",
        "report-summary",
        "projection",
    ] {
        assert_eq!(
            composed.get(KeyspaceName::Meta, &key(family)).unwrap(),
            retained.get(KeyspaceName::Meta, &key(family)).unwrap(),
        );
    }
    for family in ["search", "partition.runtime", "analysis.result"] {
        assert_eq!(
            composed.get(KeyspaceName::Meta, &key(family)).unwrap(),
            published.get(KeyspaceName::Meta, &key(family)).unwrap(),
        );
    }
    assert!(composed
        .get(KeyspaceName::Meta, &key("observation_detail"))
        .unwrap()
        .is_none());
    assert_eq!(
        current
            .database()
            .read_snapshot()
            .get(KeyspaceName::Meta, &key("search"))
            .unwrap(),
        published.get(KeyspaceName::Meta, &key("search")).unwrap(),
    );
}

#[test]
fn metadata_composition_rejects_catalog_identity_changes_and_missing_baseline_fields() {
    let workspace = workspace();
    let target = SourceStore::open(workspace.path().join("baseline"), Default::default()).unwrap();
    let current = SourceStore::open(workspace.path().join("current"), Default::default()).unwrap();
    put(&target, "catalog.count", b"confirmed directory count");
    put(&current, "catalog.count", b"other directory count");
    let cancel = AtomicBool::new(false);
    assert!(matches!(
        merge_retained(
            &target,
            &target.database().read_snapshot(),
            &current.database().read_snapshot(),
            &cancel,
        ),
        Err(AnalysisServiceError::InvalidInput(_)),
    ));
    put(&current, "catalog.count", b"confirmed directory count");
    put(
        &current,
        "physical.content.binding",
        b"another source binding",
    );
    assert!(matches!(
        merge_new(
            &target,
            &target.database().read_snapshot(),
            &current.database().read_snapshot(),
            &cancel,
        ),
        Err(AnalysisServiceError::InvalidInput(_)),
    ));
}
