use std::{ffi::OsString, path::Path, process::Command};

#[test]
fn readonly_records_reject_writer_and_database_capabilities() {
    let executable = std::env::current_exe().unwrap();
    let deps = executable.parent().unwrap();
    let mut libraries: Vec<_> = std::fs::read_dir(deps)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("libpersistence_fjall-")
                && path
                    .extension()
                    .is_some_and(|extension| extension == "rlib")
        })
        .collect();
    libraries.sort_by_key(|path| std::fs::metadata(path).unwrap().modified().unwrap());
    let mut external = OsString::from("persistence_fjall=");
    external.push(libraries.last().expect("compiled persistence_fjall rlib"));
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-workspaces/readonly-contracts");
    std::fs::create_dir_all(&directory).unwrap();
    let output = tempfile::tempdir_in(directory).unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/readonly_contracts");
    let mut cases: Vec<_> = std::fs::read_dir(fixtures)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    cases.sort_by_key(|path| {
        (
            !path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("pass_"),
            path.clone(),
        )
    });
    for source in cases {
        let text = std::fs::read_to_string(&source).unwrap();
        let result = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
            .args([
                "--edition=2021",
                "--crate-type=lib",
                "--emit=metadata",
                "--error-format=json",
            ])
            .arg("-L")
            .arg(format!("dependency={}", deps.display()))
            .arg("--out-dir")
            .arg(output.path())
            .arg("--extern")
            .arg(&external)
            .arg(&source)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&result.stderr);
        if let Some(expected) = text
            .lines()
            .next()
            .and_then(|line| line.strip_prefix("// error-code: "))
        {
            assert!(
                !result.status.success(),
                "{} exposed a forbidden capability",
                source.display()
            );
            let errors: Vec<serde_json::Value> = stderr
                .lines()
                .filter_map(|line| serde_json::from_str(line).ok())
                .filter(|value: &serde_json::Value| {
                    value["level"] == "error" && !value["code"].is_null()
                })
                .collect();
            assert!(
                !errors.is_empty(),
                "no compiler diagnostics for {}: {stderr}",
                source.display()
            );
            assert!(
                errors.iter().all(|error| error["code"]["code"] == expected),
                "{} failed for an unrelated reason: {stderr}",
                source.display()
            );
        } else {
            assert!(
                result.status.success(),
                "{} must compile: {stderr}",
                source.display()
            );
        }
    }
}
