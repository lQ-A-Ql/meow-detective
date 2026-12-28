use infrastructure::windows_platform::restrict_file_to_current_user;
use std::io::Write;

#[cfg(windows)]
#[test]
fn restricting_a_missing_file_preserves_the_windows_error_and_does_not_create_it() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("absent.json");
    let error = restrict_file_to_current_user(&missing).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    assert!(!missing.exists());
}

#[test]
fn restrict_succeeds_for_regular_file() {
    let dir = std::env::temp_dir().join(format!(
        "forensics-platform-security-test-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("restricted.txt");
    {
        let mut f = std::fs::File::create(&file).unwrap();
        f.write_all(b"secret").unwrap();
    }

    let result = restrict_file_to_current_user(&file);
    std::fs::remove_dir_all(&dir).ok();

    assert!(
        result.is_ok(),
        "restrict_file_to_current_user failed: {result:?}"
    );
}
