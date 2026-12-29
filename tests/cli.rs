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

#[test]
fn soberi_compiles_and_runs_native_code() {
    let dir = TestDir::new();
    let input = dir.0.join("demo.ot");
    let binary = dir.0.join(format!("demo{}", std::env::consts::EXE_SUFFIX));
    fs::write(&input, r#"koroche main() {
    gaz v_pol sum: i32 = 0;
    kruti i in 1 itd 10 { sum += i; }
    bazar(sum);
    bazar("size {}", std::mem::size_of::<Result<u8,u16>>());
    otebis zaebis;
}"#).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_otebis")).arg("soberi").arg(&input).arg("-o").arg(&binary).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let run = Command::new(&binary).output().unwrap();
    assert!(run.status.success());
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(stdout.starts_with("55\nsize "), "{stdout}");
}

#[test]
fn soberi_rejects_source_overwrite() {
    let dir = TestDir::new();
    let input = dir.0.join("demo.ot");
    let source = "koroche main() {}";
    fs::write(&input, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_otebis")).arg("soberi").arg(&input).arg("-o").arg(&input).output().unwrap();
    assert!(!output.status.success());
    assert_eq!(fs::read_to_string(input).unwrap(), source);
}

#[test]
fn pognali_forwards_arguments_and_exit_code() {
    let dir = TestDir::new();
    let input = dir.0.join("run.ot");
    fs::write(&input, r#"koroche main() {
        gaz arg = std::env::args().nth(1).unwrap();
        bazar(arg);
        std::process::exit(7);
    }"#).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_otebis")).current_dir(&dir.0).arg("pognali").arg(&input).arg("--").arg("a value with spaces").output().unwrap();
    assert_eq!(output.status.code(), Some(7), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "a value with spaces\n");
}

#[test]
fn prover_checks_without_a_binary_and_rejects_moved_values() {
    let dir = TestDir::new();
    let input = dir.0.join("check.ot");
    fs::write(&input, "koroche main() { gaz s = String::from(\"hello\"); bazar(s); }").unwrap();
    let tool = env!("CARGO_BIN_EXE_otebis");
    let output = Command::new(tool).current_dir(&dir.0).arg("prover").arg(&input).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(!dir.0.join("otebis-out").exists());
    fs::write(&input, "koroche main() { gaz s = String::from(\"hello\"); gaz other = s; bazar(s); bazar(other); }").unwrap();
    let output = Command::new(tool).current_dir(&dir.0).arg("prover").arg(&input).output().unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("E0382"), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(String::from_utf8_lossy(&output.stderr).contains("ти куда полез?"));
}

#[test]
fn examples_execute_correctly() {
    let dir = TestDir::new();
    for (name, expected) in [("sum.ot", "55\n"), ("results.ot", "zaebis: 42\nne_vyvez: a positive number is required\nne_vyvez: invalid digit found in string\n"), ("loops.ot", "12\n")] {
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples").join(name);
        let result = Command::new(env!("CARGO_BIN_EXE_otebis")).current_dir(&dir.0).arg("pognali").arg(source).output().unwrap();
        assert!(result.status.success(), "{name}: {}", String::from_utf8_lossy(&result.stderr));
        assert_eq!(String::from_utf8_lossy(&result.stdout), expected, "{name}");
    }
}

#[test]
fn emit_llvm_is_independent_of_rustc() {
    let dir = TestDir::new();
    let input = dir.0.join("native.ot");
    fs::write(&input, "koroche add(a:i32,b:i32)->i32 { otebis a+b; } koroche main(){ bazar(add(20,22)); }").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_otebis")).env("OTEBIS_RUSTC", "__invalid_rustc_path__").arg("emit-llvm").arg(&input).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let ir = String::from_utf8_lossy(&output.stdout);
    assert!(ir.contains("define i32 @main()"));
    assert!(ir.contains("add i32"));
    assert!(ir.starts_with("; Generated directly from Otebis typed AST"));
}
