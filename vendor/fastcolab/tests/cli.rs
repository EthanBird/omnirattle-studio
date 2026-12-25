use std::process::Command;
use tempfile::tempdir;

#[test]
fn local_paths_work_without_python() {
    let home = tempdir().unwrap();
    let conf = home.path().join("state.json");
    std::fs::write(&conf,r#"{"demo":{"name":"demo","endpoint":"a:b","url":"https://example.invalid","token":"never_print_this","accelerator":"T4"}}"#).unwrap();
    for (args, expected) in [
        (vec!["version"], "Version: 0.8.1"),
        (vec!["help", "exec"], "--timeout"),
        (vec!["url", "-s", "demo"], "?dbu=%2Ftun%2Fm%2Fa%3Ab#"),
        (vec!["status", "--local"], "Hardware: T4"),
        (vec!["sessions", "--local"], "[demo]"),
        (vec!["log"], "No session history"),
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_fastcolab"))
            .env("USERPROFILE", home.path())
            .env("HOME", home.path())
            .env("FASTCOLAB_UPSTREAM", home.path().join("absent"))
            .arg("--config")
            .arg(&conf)
            .args(&args)
            .output()
            .unwrap();
        let msg = String::from_utf8(out.stdout).unwrap();
        assert!(
            out.status.success() && msg.contains(expected),
            "{args:?}: {msg} {:?}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(!msg.contains("never_print_this"));
    }
}
