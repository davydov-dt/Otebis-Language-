use std::{fs, path::PathBuf, process::Command, time::{SystemTime, UNIX_EPOCH}};

struct TestDir(PathBuf);
impl TestDir {
    fn new() -> Self {
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("otebis-test-{}-{nonce}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for TestDir { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }

#[test]
fn emit_command_lowers_source() {
    let dir = TestDir::new();
    let input = dir.0.join("demo.ot");
    fs::write(&input, "koroche main() { gaz x = 1; otebis zaebis; }").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_otebis")).arg("emit").arg(&input).output().unwrap();
    assert!(output.status.success());
    assert_eq!(String::from_utf8_lossy(&output.stdout), "fn main() { let x = 1; return (); }");
}

#[test]
fn emit_reports_original_source_position() {
    let dir = TestDir::new();
    let input = dir.0.join("bad.ot");
    fs::write(&input, "koroche main() { gaz x = [1); }").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_otebis")).arg("emit").arg(&input).output().unwrap();
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("bad.ot:1:"), "{error}");
    assert!(error.contains("ne_vyvez: expected `]`, found `)`"), "{error}");
}
