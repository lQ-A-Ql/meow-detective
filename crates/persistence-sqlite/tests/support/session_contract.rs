use std::{ffi::OsString, path::Path, process::Command};

pub fn check(manifest: &str, dependencies: &[&str]) {
    let executable = std::env::current_exe().unwrap();
    let deps = executable.parent().unwrap();
    let output = tempfile::tempdir().unwrap();
    let mut externs = Vec::new();
    for dependency in dependencies {
        let prefix = format!("lib{dependency}-");
        let mut candidates: Vec<_> = std::fs::read_dir(deps)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with(&prefix)
                    && path
                        .extension()
                        .is_some_and(|extension| extension == "rlib")
            })
            .collect();
        candidates.sort_by_key(|path| std::fs::metadata(path).unwrap().modified().unwrap());
        let library = candidates.last().expect("compiled dependency rlib");
        let mut value = OsString::from(format!("{dependency}="));
        value.push(library);
        externs.push(value);
    }
    let fixtures = Path::new(manifest).join("tests/session_contracts");
    let mut cases: Vec<_> = std::fs::read_dir(fixtures)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    // A valid external consumer must compile before negative fixtures are meaningful.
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
        let mut compiler =
            Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()));
        compiler
            .args([
                "--edition=2021",
                "--crate-type=lib",
                "--emit=metadata",
                "--error-format=json",
            ])
            .arg("-L")
            .arg(format!("dependency={}", deps.display()))
            .arg("--out-dir")
            .arg(output.path());
        for external in &externs {
            compiler.arg("--extern").arg(external);
        }
        let result = compiler.arg(&source).output().unwrap();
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
                "{} produced no compiler diagnostics: {stderr}",
                source.display()
            );
            assert!(
                errors.iter().all(|error| error["code"]["code"] == expected),
                "{} failed for an unrelated reason: {stderr}",
                source.display()
            );
            for expected_message in text
                .lines()
                .filter_map(|line| line.strip_prefix("// error-message: "))
            {
                assert!(
                    errors.iter().any(|error| {
                        error["message"]
                            .as_str()
                            .is_some_and(|message| message.contains(expected_message))
                    }),
                    "{} did not report the expected boundary '{expected_message}': {stderr}",
                    source.display()
                );
            }
        } else {
            assert!(
                result.status.success(),
                "{} must compile: {stderr}",
                source.display()
            );
        }
    }
}
