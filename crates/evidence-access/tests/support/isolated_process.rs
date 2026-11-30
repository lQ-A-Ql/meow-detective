use std::{
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub fn run_in_child(test: &str, environment: &[(&str, &str)]) -> bool {
    const CHILD_TEST: &str = "FORENSICS_ISOLATED_TEST";
    if std::env::var(CHILD_TEST).ok().as_deref() == Some(test) {
        return false;
    }
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env(CHILD_TEST, test)
        .envs(environment.iter().copied())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("isolated test exceeded 30 seconds: {test}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let result = child.wait_with_output().unwrap();
    assert!(
        result.status.success(),
        "{test}\n{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(
        String::from_utf8_lossy(&result.stdout).contains("1 passed; 0 failed"),
        "isolated process did not execute exactly one passing test: {test}"
    );
    true
}
