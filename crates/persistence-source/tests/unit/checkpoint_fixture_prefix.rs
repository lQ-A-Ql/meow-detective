use crate::repositories::{
    analysis_scan_repo::ANALYSIS_SCAN_REVISION_KEY, source_meta_repo::SourceMetaRepo,
};
use crate::SourceWriteSession;

use super::{
    clear_analysis_candidate_scan_checkpoints, count_analysis_checkpoints,
    count_diagnostic_analysis_checkpoints, set_analysis_control_commit_failure,
};

#[test]
fn checkpoint_fixture_count_and_clear_preserve_revision_and_similar_keys() {
    let source = SourceWriteSession::open_in_memory("checkpoint-fixture").unwrap();
    let meta = SourceMetaRepo::new(&source);
    let checkpoint = "analysis_candidate_scan:diagnostic:fixture";
    let similar = "analysisXcandidateXscan:diagnostic:fixture";
    meta.write(ANALYSIS_SCAN_REVISION_KEY, "41").unwrap();
    meta.write(checkpoint, "{}").unwrap();
    meta.write(similar, "unrelated").unwrap();

    assert_eq!(count_analysis_checkpoints(&source).unwrap(), 1);
    assert_eq!(count_diagnostic_analysis_checkpoints(&source).unwrap(), 1);

    clear_analysis_candidate_scan_checkpoints(&source).unwrap();

    assert_eq!(count_analysis_checkpoints(&source).unwrap(), 0);
    assert_eq!(meta.read(checkpoint).unwrap(), None);
    assert_eq!(meta.read_revision(ANALYSIS_SCAN_REVISION_KEY).unwrap(), 41);
    assert_eq!(meta.read(similar).unwrap().as_deref(), Some("unrelated"));
}

#[test]
fn checkpoint_failure_fixture_allows_revision_writes() {
    let source = SourceWriteSession::open_in_memory("checkpoint-failure-fixture").unwrap();
    let meta = SourceMetaRepo::new(&source);
    let checkpoint = "analysis_candidate_scan:complete:fixture";
    set_analysis_control_commit_failure(&source, true).unwrap();

    meta.write(ANALYSIS_SCAN_REVISION_KEY, "7").unwrap();
    assert!(meta.write(checkpoint, "{}").is_err());
    assert_eq!(meta.read_revision(ANALYSIS_SCAN_REVISION_KEY).unwrap(), 7);
    assert_eq!(count_analysis_checkpoints(&source).unwrap(), 0);

    set_analysis_control_commit_failure(&source, false).unwrap();
    meta.write(checkpoint, "{}").unwrap();
    assert_eq!(count_analysis_checkpoints(&source).unwrap(), 1);
}
