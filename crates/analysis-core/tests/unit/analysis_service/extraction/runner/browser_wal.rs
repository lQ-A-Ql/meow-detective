use super::{run_analysis_extraction, SourceFixture};
use artifacts_browser::test_support::{ChromiumHistoryWal, HistoryUrl, HistoryVisit};
use domain::{DataSourceId, DataSourcePlatform, EntryType, FileEntry, FileEntryId};
use persistence_source::repositories::artifact_repo::ArtifactRepo;
use std::{cell::Cell, io::Read, path::Path};

const SOURCE: &str = "source-linux";
const HISTORY: &str = "[P1]/Users/A/AppData/Local/Google/Chrome/User Data/Default/History";

fn entry(root: &Path, id: &str, path: String) -> FileEntry {
    let bytes = std::fs::read(root.join(id)).unwrap();
    FileEntry {
        id: FileEntryId(id.into()),
        parent_id: None,
        data_source_id: DataSourceId(SOURCE.into()),
        name: path.rsplit('/').next().unwrap().into(),
        path,
        entry_type: EntryType::File,
        size: Some(bytes.len() as u64),
        ext: None,
        deleted: false,
        hidden: false,
        system: false,
        encrypted: false,
        read_only: true,
        archive: false,
        unix_mode: None,
        created_at: None,
        modified_at: None,
        accessed_at: None,
        changed_at: None,
        hash_sha256: Some(infrastructure::hashing::sha256_bytes(&bytes)),
    }
}

fn history(writer: &ChromiumHistoryWal, first: i64, last: i64) {
    writer
        .append_visits(
            &(first..=last)
                .map(|id| HistoryVisit {
                    id,
                    url_id: 1,
                    raw_time: Some(13300000000000001 + id),
                })
                .collect::<Vec<_>>(),
        )
        .unwrap();
}

fn ids(connection: &SourceFixture) -> Vec<String> {
    let mut artifacts = ArtifactRepo::new(&connection.connection)
        .list_by_family(Some("BrowserHistory"))
        .unwrap();
    artifacts.sort_by(|left, right| left.id.0.cmp(&right.id.0));
    artifacts
        .into_iter()
        .map(|artifact| artifact.id.0)
        .collect()
}

#[test]
fn wal_discovery_full_streaming_checkpoint_reuse_and_failed_replacement_are_atomic() {
    let workspace = tempfile::tempdir().unwrap();
    let writer = ChromiumHistoryWal::create(
        workspace.path(),
        &[HistoryUrl {
            id: 1,
            url: Some("https://example.test/"),
            title: Some("Page"),
            visit_count: 2107,
            raw_time: Some(13300000000000001),
        }],
        &[],
    )
    .unwrap();
    history(&writer, 1, 1);
    writer.checkpoint().unwrap();
    history(&writer, 2, 2107);
    let main = writer.database_bytes().unwrap();
    let wal = writer.wal_bytes().unwrap();
    std::fs::write(workspace.path().join("history"), &main).unwrap();
    std::fs::write(workspace.path().join("wal"), &wal).unwrap();
    let mut connection = super::source_connection();
    super::insert_file(
        &connection.connection,
        entry(workspace.path(), "history", HISTORY.into()),
    );
    super::insert_file(
        &connection.connection,
        entry(workspace.path(), "wal", format!("{HISTORY}-wal")),
    );
    let reads = Cell::new(0);
    let mut reader = |id: &FileEntryId| -> Result<Box<dyn Read>, std::io::Error> {
        reads.set(reads.get() + 1);
        Ok(Box::new(std::fs::File::open(workspace.path().join(&id.0))?))
    };
    let first = run_analysis_extraction(
        &mut connection.connection,
        "case-browser",
        DataSourcePlatform::Windows,
        &["BrowserHistory"],
        &mut reader,
    )
    .unwrap();
    assert_eq!(first.artifact_count, 2107, "{:?}", first.warnings);
    assert_eq!(ids(&connection).len(), 2107);
    let artifacts = ArtifactRepo::new(&connection.connection)
        .list_by_family(Some("BrowserHistory"))
        .unwrap();
    let raw = artifacts
        .iter()
        .find(|artifact| {
            artifact
                .attrs
                .get("visitId")
                .is_some_and(|value| value.to_string().trim_matches('"') == "2107")
        })
        .and_then(|artifact| artifact.attrs.get("rawTimestamp"))
        .expect("browser artifact raw timestamp")
        .to_string()
        .trim_matches('"')
        .to_string();
    assert_eq!(raw, (13300000000000001i64 + 2107).to_string());
    assert_eq!(reads.get(), 2);
    let replay = run_analysis_extraction(
        &mut connection.connection,
        "case-browser",
        DataSourcePlatform::Windows,
        &["BrowserHistory"],
        &mut reader,
    )
    .unwrap();
    assert!(replay.checkpoint_hit_count > 0);
    assert_eq!(reads.get(), 2);
    let previous = ids(&connection);
    history(&writer, 2108, 2200);
    let updated = writer.wal_bytes().unwrap();
    std::fs::write(workspace.path().join("wal"), &updated).unwrap();
    super::publish_catalog_change(
        &connection.connection,
        entry(workspace.path(), "wal", format!("{HISTORY}-wal")),
    );
    persistence_source::test_fixtures::set_analysis_control_commit_failure(
        &connection.connection,
        true,
    )
    .unwrap();
    assert!(run_analysis_extraction(
        &mut connection.connection,
        "case-browser",
        DataSourcePlatform::Windows,
        &["BrowserHistory"],
        &mut reader
    )
    .is_err());
    assert_eq!(ids(&connection), previous);
    persistence_source::test_fixtures::set_analysis_control_commit_failure(
        &connection.connection,
        false,
    )
    .unwrap();
    let refreshed = run_analysis_extraction(
        &mut connection.connection,
        "case-browser",
        DataSourcePlatform::Windows,
        &["BrowserHistory"],
        &mut reader,
    )
    .unwrap();
    assert_eq!(refreshed.artifact_count, 2200, "{:?}", refreshed.warnings);
    assert_eq!(ids(&connection).len(), 2200);
    assert_eq!(
        std::fs::read(workspace.path().join("history")).unwrap(),
        main
    );
    assert_eq!(
        std::fs::read(workspace.path().join("wal")).unwrap(),
        updated
    );
}
