use super::*;
use std::{fs, fs::OpenOptions, io::Write};

fn read_pending(fixture: &Fixture) -> PendingResults<'_> {
    read_results(
        &fixture.conn,
        fixture.root.path(),
        &fixture.case,
        request(fixture, Some(fixture.file_ref())),
    )
    .unwrap()
}

fn assert_same_catalog(fixture: &Fixture, generation: &str) {
    assert_eq!(
        fixture.file_ref().generation().unwrap().generation(),
        generation
    );
    assert_eq!(
        persistence_sqlite::repositories::SourceRevisionRepo::new(&fixture.conn)
            .current(&fixture.case.0, &fixture.source.source_id)
            .unwrap()
            .0,
        fixture.source
    );
}

#[test]
fn child_rewrite_after_metadata_sampling_invalidates_real_digest_results() {
    let mut fixture = Fixture::new();
    let digest = fixture.calculate_file_digest();
    assert_eq!(digest.value, hex::encode(Sha256::digest(OLD_BYTES)));
    assert_eq!(digest.byte_length, OLD_BYTES.len() as u64);
    let reference = fixture.file_ref();
    let generation = reference.generation().unwrap().generation().to_owned();
    let pending = read_pending(&fixture);
    assert_eq!(pending.results.len(), 1);
    assert_eq!(pending.results[0].digest.value, digest.value);
    assert!(!pending.results[0].stale);
    let path = fixture.child_path();
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    let replacement = vec![b'X'; OLD_BYTES.len()];
    let mut writer = OpenOptions::new().write(true).open(&path).unwrap();
    writer.write_all(&replacement).unwrap();
    writer
        .set_times(std::fs::FileTimes::new().set_modified(modified))
        .unwrap();
    writer.sync_all().unwrap();
    drop(writer);
    assert_eq!(fs::metadata(&path).unwrap().len(), OLD_BYTES.len() as u64);
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), modified);
    assert_same_catalog(&fixture, &generation);
    assert!(
        matches!(pending.finish(), Err(DigestServiceError::EvidenceChanged)),
        "a child changed after the original metadata sample"
    );
}

#[test]
fn child_replacement_or_deletion_after_sampling_invalidates_results() {
    for replacement in [false, true] {
        let mut fixture = Fixture::new();
        fixture.calculate_file_digest();
        let generation = fixture
            .file_ref()
            .generation()
            .unwrap()
            .generation()
            .to_owned();
        let pending = read_pending(&fixture);
        let child = fixture.child_path();
        let changed = if replacement {
            let other = child.with_file_name("replacement.txt");
            fs::write(&other, OLD_BYTES).unwrap();
            fs::rename(&other, &child)
        } else {
            fs::remove_file(&child)
        };
        if let Err(error) = changed {
            #[cfg(windows)]
            {
                assert_eq!(error.raw_os_error(), Some(32), "{error:?}");
                assert_eq!(fs::read(&child).unwrap(), OLD_BYTES);
                assert!(!pending.finish().unwrap()[0].stale);
                continue;
            }
            #[cfg(not(windows))]
            panic!("fixture mutation failed: {error:?}");
        }
        assert_same_catalog(&fixture, &generation);
        assert!(
            matches!(pending.finish(), Err(DigestServiceError::EvidenceChanged)),
            "path identity must survive neither replacement nor deletion"
        );
    }
}

#[test]
fn empty_and_source_only_file_results_keep_the_child_binding() {
    for source_only in [false, true] {
        let fixture = Fixture::new();
        if source_only {
            fixture.save(&fixture.record(
                false,
                "sha256",
                &fixture.source_fingerprint(),
                "source-only-digest",
            ));
        }
        let pending = read_pending(&fixture);
        assert_eq!(pending.results.len(), usize::from(source_only));
        fs::write(
            fixture.child_path(),
            b"changed child without a catalog change",
        )
        .unwrap();
        assert!(matches!(
            pending.finish(),
            Err(DigestServiceError::EvidenceChanged)
        ));
    }
}

#[test]
fn unchanged_child_keeps_a_real_digest_current() {
    let mut fixture = Fixture::new();
    let digest = fixture.calculate_file_digest();
    let pending = read_pending(&fixture);
    let listed = pending.finish().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].digest.value, digest.value);
    assert_eq!(listed[0].digest.byte_length, OLD_BYTES.len() as u64);
    assert!(!listed[0].stale);
}
