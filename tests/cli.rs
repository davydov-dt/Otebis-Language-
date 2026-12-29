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
    let output = Command::new(env!("CARGO_BIN_EXE_otebis")).arg("emit-rust").arg(&input).output().unwrap();
    assert!(output.status.success());
    assert_eq!(String::from_utf8_lossy(&output.stdout), "fn main() { let x = 1; return (); }");
}

#[test]
fn emit_reports_original_source_position() {
    let dir = TestDir::new();
    let input = dir.0.join("bad.ot");
    fs::write(&input, "koroche main() { gaz x = [1); }").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_otebis")).arg("emit-rust").arg(&input).output().unwrap();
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
    let output = Command::new(env!("CARGO_BIN_EXE_otebis")).args(["soberi", "--backend", "rust"]).arg(&input).arg("-o").arg(&binary).output().unwrap();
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
    let output = Command::new(env!("CARGO_BIN_EXE_otebis")).current_dir(&dir.0).args(["pognali", "--backend", "rust"]).arg(&input).arg("--").arg("a value with spaces").output().unwrap();
    assert_eq!(output.status.code(), Some(7), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "a value with spaces\n");
}

#[test]
fn prover_checks_without_a_binary_and_rejects_moved_values() {
    let dir = TestDir::new();
    let input = dir.0.join("check.ot");
    fs::write(&input, "koroche main() { gaz s = String::from(\"hello\"); bazar(s); }").unwrap();
    let tool = env!("CARGO_BIN_EXE_otebis");
    let output = Command::new(tool).current_dir(&dir.0).args(["prover", "--backend", "rust"]).arg(&input).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(!dir.0.join("otebis-out").exists());
    fs::write(&input, "koroche main() { gaz s = String::from(\"hello\"); gaz other = s; bazar(s); bazar(other); }").unwrap();
    let output = Command::new(tool).current_dir(&dir.0).args(["prover", "--backend", "rust"]).arg(&input).output().unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("E0382"), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(String::from_utf8_lossy(&output.stderr).contains("ти куда полез?"));
}

#[test]
fn examples_execute_correctly() {
    let dir = TestDir::new();
    for (name, expected) in [("sum.ot", "55\n"), ("results.ot", "zaebis: 42\nne_vyvez: a positive number is required\nne_vyvez: invalid digit found in string\n"), ("loops.ot", "12\n")] {
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples").join(name);
        let result = Command::new(env!("CARGO_BIN_EXE_otebis")).current_dir(&dir.0).args(["pognali", "--backend", "rust"]).arg(source).output().unwrap();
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

fn llvm_tools_available() -> bool {
    let mut tools = vec![("OTEBIS_LLVM_OPT", "opt"), ("OTEBIS_LLVM_LLC", "llc"), ("OTEBIS_CC", "cc")];
    if std::env::var_os("OTEBIS_CLANG").is_some() { tools = vec![("OTEBIS_CLANG", "clang")]; }
    let available = tools.iter().all(|(var, default)| Command::new(std::env::var_os(var).unwrap_or_else(|| (*default).into())).arg("--version").output().is_ok_and(|o| o.status.success()));
    assert!(available || std::env::var_os("OTEBIS_TEST_LLVM").is_none(), "LLVM test toolchain is required but missing");
    available
}

#[test]
fn llvm_backend_builds_and_runs_without_rustc() {
    if !llvm_tools_available() { eprintln!("skipped LLVM executable test: LLVM/linker not installed"); return; }
    let dir = TestDir::new();
    let source = dir.0.join("native.ot");
    let program = r#"koroche add(a:i64,b:i64)->i64 { otebis a+b; }
    koroche main() {
        gaz x:i64 = add(20,22); bazar(x);
        bazar(1.0f64 / 2.0); bazar(false && (1/0 == 0));
        bazar("Привет LLVM"); otebis zaebis;
    }"#;
    fs::write(&source, program).unwrap();
    let binary = dir.0.join(format!("native{}", std::env::consts::EXE_SUFFIX));
    let build = Command::new(env!("CARGO_BIN_EXE_otebis")).env("OTEBIS_RUSTC", "__invalid_rustc_path__").args(["soberi", "--backend", "llvm"]).arg(&source).arg("-o").arg(&binary).output().unwrap();
    assert!(build.status.success(), "{}", String::from_utf8_lossy(&build.stderr));
    let out = Command::new(binary).output().unwrap();
    assert!(out.status.success()); assert_eq!(String::from_utf8_lossy(&out.stdout), "42\n0.5\nfalse\nПривет LLVM\n");
}

#[test]
fn llvm_branching_and_early_returns_are_native() {
    if !llvm_tools_available() { return; }
    let dir = TestDir::new(); let source = dir.0.join("branches.ot");
    fs::write(&source, "koroche classify(x:i32)->i32 { esli x>0 { otebis 1; } inache esli x<0 { otebis -1; } inache { otebis 0; } } koroche main(){ bazar(classify(1)); bazar(classify(0)); bazar(classify(-1)); }").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_otebis")).current_dir(&dir.0).args(["pognali", "--backend", "llvm"]).arg(source).output().unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    assert_eq!(String::from_utf8_lossy(&result.stdout), "1\n0\n-1\n");
}

#[test]
fn llvm_while_break_and_continue_execute_natively() {
    if !llvm_tools_available() { return; }
    let dir = TestDir::new(); let source = dir.0.join("while.ot");
    fs::write(&source, "koroche main(){ gaz v_pol n=0; gaz v_pol sum=0; poka n<10 { n+=1; esli n==3 { dalshe; } esli n==6 { hvatit; } sum+=n; } bazar(sum); }").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_otebis")).current_dir(&dir.0).args(["pognali", "--backend", "llvm"]).arg(source).output().unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr)); assert_eq!(String::from_utf8_lossy(&result.stdout), "12\n");
}

#[test]
fn llvm_ranges_include_edges_without_overflow() {
    if !llvm_tools_available() { return; }
    let dir = TestDir::new(); let source = dir.0.join("range.ot");
    fs::write(&source, "koroche main(){ gaz v_pol sum=0; kruti i in 1 itd 10 { sum+=i; } bazar(sum); kruti i in 2147483647 itd 2147483647 { bazar(i); } kruti i in 0..3 { esli i==1 { dalshe; } bazar(i); } kruti i in 4 itd 3 { bazar(1000); } }").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_otebis")).current_dir(&dir.0).args(["pognali", "--backend", "llvm"]).arg(source).output().unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr)); assert_eq!(String::from_utf8_lossy(&result.stdout), "55\n2147483647\n0\n2\n");
}

#[test]
fn llvm_optional_semicolons_keep_multiline_expressions() {
    if !llvm_tools_available() { return; }
    let dir = TestDir::new(); let source = dir.0.join("newline.ot");
    fs::write(&source, "koroche main(){\n gaz v_pol x=1\n x += 2\n + 3\n bazar(x)\n otebis zaebis\n}").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_otebis")).current_dir(&dir.0).args(["pognali", "--backend", "llvm"]).arg(source).output().unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr)); assert_eq!(String::from_utf8_lossy(&result.stdout), "6\n");
}

#[test]
fn llvm_compiles_a_short_script_without_explicit_main() {
    if !llvm_tools_available() { return; }
    let dir = TestDir::new(); let source = dir.0.join("script.ot");
    fs::write(&source, "gaz v_pol summa=0\nkruti i in 1 itd 10 {\n summa += i\n}\nbazar(summa)\n").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_otebis")).current_dir(&dir.0).args(["pognali", "--backend", "llvm"]).arg(source).output().unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr)); assert_eq!(String::from_utf8_lossy(&result.stdout), "55\n");
}

#[test]
fn llvm_bazar_named_interpolation_and_format_injection_are_safe() {
    if !llvm_tools_available() { return; }
    let dir = TestDir::new(); let source = dir.0.join("interpolation.ot");
    fs::write(&source, "gaz summa=55\ngaz ok=true\nbazar(\"Сумма: {summa}; {ok}; {} — 100% и {{скобки}}, %n\", 2.5)\n").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_otebis")).current_dir(&dir.0).args(["pognali", "--backend", "llvm"]).arg(source).output().unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr)); assert_eq!(String::from_utf8_lossy(&result.stdout), "Сумма: 55; true; 2.5 — 100% и {скобки}, %n\n");
}

#[test]
fn llvm_expression_functions_infer_local_returns() {
    if !llvm_tools_available() { return; }
    let dir = TestDir::new(); let source = dir.0.join("exprfun.ot");
    fs::write(&source, "koroche square(n:i32) = n*n\n gaz x = square(7)\n bazar(\"Ответ: {x}\")\n").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_otebis")).current_dir(&dir.0).args(["pognali", "--backend", "llvm"]).arg(source).output().unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr)); assert_eq!(String::from_utf8_lossy(&result.stdout), "Ответ: 49\n");
}

#[test]
fn llvm_prover_checks_ir_and_rejects_bad_types_without_rustc() {
    if !llvm_tools_available() { return; }
    let dir = TestDir::new(); let source = dir.0.join("native_check.ot");
    fs::write(&source, "gaz n=42\nbazar(n)\n").unwrap();
    let execute = || Command::new(env!("CARGO_BIN_EXE_otebis")).env("OTEBIS_RUSTC", "__invalid_rustc_path__").current_dir(&dir.0).args(["prover", "--backend", "llvm"]).arg(&source).output().unwrap();
    let out = execute(); assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr)); assert!(!dir.0.join("otebis-out").exists());
    fs::write(&source, "gaz x:i32 = false\n").unwrap();
    let out = execute(); assert!(!out.status.success()); assert!(String::from_utf8_lossy(&out.stderr).contains("expected i32, found bool"));
}

#[test]
fn llvm_pofig_discards_values_explicitly() {
    if !llvm_tools_available() { return; }
    let dir = TestDir::new(); let source = dir.0.join("discard.ot");
    fs::write(&source, "koroche work()->i32 { bazar(\"work\"); otebis 7; }\npofig work()\nbazar(\"done\")\n").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_otebis")).current_dir(&dir.0).args(["pognali", "--backend", "llvm"]).arg(source).output().unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr)); assert_eq!(String::from_utf8_lossy(&result.stdout), "work\ndone\n");
}

#[test]
fn llvm_pizdec_is_a_terminating_native_statement() {
    if !llvm_tools_available() { return; }
    let dir = TestDir::new(); let source = dir.0.join("panic.ot");
    fs::write(&source, "koroche fail()->i32 { gaz code=7; pizdec(\"pizdec {code}\") }\nbazar(fail())\n").unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_otebis")).current_dir(&dir.0).args(["pognali", "--backend", "llvm"]).arg(source).output().unwrap();
    assert_eq!(result.status.code(), Some(1), "{}", String::from_utf8_lossy(&result.stderr)); assert_eq!(String::from_utf8_lossy(&result.stdout), "pizdec 7\n");
}

#[test]
fn default_backend_is_direct_llvm_and_rust_is_opt_in() {
    let dir = TestDir::new(); let source = dir.0.join("default.ot");
    fs::write(&source, "gaz x = 42\nbazar(\"Ответ: {x}\")\n").unwrap();
    let emit = Command::new(env!("CARGO_BIN_EXE_otebis")).env("OTEBIS_RUSTC", "__invalid_rustc_path__").arg("emit").arg(&source).output().unwrap();
    assert!(emit.status.success()); assert!(String::from_utf8_lossy(&emit.stdout).starts_with("; Generated directly from Otebis typed AST"));
    if !llvm_tools_available() { return; }
    let run = Command::new(env!("CARGO_BIN_EXE_otebis")).env("OTEBIS_RUSTC", "__invalid_rustc_path__").current_dir(&dir.0).arg("pognali").arg(source).output().unwrap();
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr)); assert_eq!(String::from_utf8_lossy(&run.stdout), "Ответ: 42\n");
}

#[test]
fn quickstart_example_is_executable_with_the_default_backend() {
    if !llvm_tools_available() { return; }
    let dir = TestDir::new(); let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/quickstart.ot");
    let result = Command::new(env!("CARGO_BIN_EXE_otebis")).current_dir(&dir.0).arg("pognali").arg(source).output().unwrap();
    assert!(result.status.success()); assert_eq!(String::from_utf8_lossy(&result.stdout), "Сумма: 55\nКвадрат семи: 49\n");
}

#[test]
fn llvm_string_allocation_print_length_and_nested_scope_cleanup() {
    if !llvm_tools_available() { return; }
    let dir = TestDir::new(); let source = dir.0.join("owned.ot");
    fs::write(&source, r#"koroche greet()->i64 {
        gaz word = String("Привет")
        esli true { gaz other = String("мир"); bazar("{word}, {other}!") }
        kruti i in 1 itd 3 {
            gaz temp = String("x")
            esli i==1 { dalshe }
            esli i==3 { hvatit }
            bazar(temp)
        }
        otebis len(word)
    }
    bazar(greet())
    bazar(String("%n"))
    bazar(len(String("")))
    pofig String("discarded")
    "#).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_otebis")).current_dir(&dir.0).arg("pognali").arg(source).output().unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    assert_eq!(String::from_utf8_lossy(&result.stdout), "Привет, мир!\nx\n12\n%n\n0\n");
}

#[test]
fn llvm_string_concat_and_clone_preserve_independent_values() {
    if !llvm_tools_available() { return; }
    let dir = TestDir::new(); let source = dir.0.join("concat.ot");
    fs::write(&source, r#"gaz a=String("Привет")
    gaz b=clone(a)
    gaz c=a+", "+b+String("!")
    bazar(c)
    bazar(a)
    bazar(b)
    bazar(len(c))
    bazar(""+"ok")
    bazar(clone(String("temporary")))"#).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_otebis")).current_dir(&dir.0).arg("pognali").arg(source).output().unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    assert_eq!(String::from_utf8_lossy(&result.stdout), "Привет, Привет!\nПривет\nПривет\n27\nok\ntemporary\n");
}

#[test]
fn llvm_string_ownership_moves_reassignment_and_self_move() {
    if !llvm_tools_available() { return; }
    let dir = TestDir::new(); let source = dir.0.join("moves.ot");
    fs::write(&source, r#"gaz v_pol a=String("first")
    gaz b=a
    a=String("second")
    a=a
    gaz v_pol c=String("third")
    c=a
    a=String("fourth")
    bazar("{b} {c} {a}")
    kruti i in 1 itd 3 {
       gaz t=String("loop")
       gaz u=t
       esli i==2 { dalshe }
       bazar(u)
    }
    esli true { gaz q=b; bazar(q) }"#).unwrap();
    let result=Command::new(env!("CARGO_BIN_EXE_otebis")).current_dir(&dir.0).arg("pognali").arg(source).output().unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    assert_eq!(String::from_utf8_lossy(&result.stdout), "first second fourth\nloop\nloop\nfirst\n");
}

#[test]
fn llvm_string_ownership_transfers_through_functions_and_returns() {
    if !llvm_tools_available() { return; }
    let dir = TestDir::new(); let source = dir.0.join("stringfunc.ot");
    fs::write(&source, r#"koroche id(s:String)->String { otebis s }
    koroche decorated(s:String) = "["+s+"]"
    koroche bytes(s:String)->i64 { otebis len(s) }
    koroche pick(a:String,b:String,first:bool)->String {
        esli first { otebis a } inache { otebis b }
    }
    gaz v_pol a=String("Привет")
    gaz b=id(a)
    a=decorated(clone(b))
    bazar("{a} {}",bytes(b))
    bazar(pick(String("one"),String("two"),false))
    pofig id(a)
    "#).unwrap();
    let result=Command::new(env!("CARGO_BIN_EXE_otebis")).current_dir(&dir.0).arg("pognali").arg(source).output().unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    assert_eq!(String::from_utf8_lossy(&result.stdout), "[Привет] 12\ntwo\n");
}

#[test]
fn llvm_result_scalar_constructors_and_exhaustive_match() {
    if !llvm_tools_available() { return; }
    let dir = TestDir::new(); let source = dir.0.join("result.ot");
    fs::write(&source, r#"koroche safe(n:i32)->Result<i64,str> {
        esli n<0 { otebis ne_vyvez("negative") }
        otebis zaebis(42i64)
    }
    gaz v_pol r:Result<i64,str> = zaebis(-5i64)
    razberi r { zaebis(value)=>{ bazar(value) }, ne_vyvez(msg)=>{ bazar(msg) } }
    r=safe(-1)
    razberi r { ne_vyvez(msg)=>{bazar(msg)}, zaebis(value)=>{bazar(value)} }
    gaz f:Result<f64,bool> = zaebis(-1.25)
    razberi f { zaebis(value)=>{bazar(value)},ne_vyvez(error)=>{bazar(error)} }
    gaz b:Result<f64,bool> = ne_vyvez(true)
    razberi b {zaebis(value)=>{bazar(value)},ne_vyvez(error)=>{bazar(error)} }
    "#).unwrap();
    let result=Command::new(env!("CARGO_BIN_EXE_otebis")).current_dir(&dir.0).arg("pognali").arg(source).output().unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    assert_eq!(String::from_utf8_lossy(&result.stdout), "-5\nnegative\n-1.25\ntrue\n");
}

#[test]
fn llvm_ti_pon_propagates_error_and_unwraps_success() {
    if !llvm_tools_available() { return; }
    let dir = TestDir::new(); let source = dir.0.join("propagate.ot");
    fs::write(&source, r#"koroche safe(n:i32)->Result<i32,str> {
        esli n<0 { otebis ne_vyvez("negative") }
        otebis zaebis(n*2)
    }
    koroche flow(n:i32)->Result<i32,str> {
        gaz owned=String("scope")
        gaz v_pol x=safe(n) ti_pon
        x=safe(x) ti_pon
        bazar(owned)
        otebis zaebis(x+1)
    }
    razberi flow(3) {zaebis(x)=>{bazar(x)},ne_vyvez(e)=>{bazar(e)}}
    razberi flow(-3) {zaebis(x)=>{bazar(x)},ne_vyvez(e)=>{bazar(e)}}
    "#).unwrap();
    let result=Command::new(env!("CARGO_BIN_EXE_otebis")).current_dir(&dir.0).arg("pognali").arg(source).output().unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    assert_eq!(String::from_utf8_lossy(&result.stdout), "scope\n13\nnegative\n");
}

#[test]
fn llvm_owning_result_moves_strings_through_variants_and_propagation() {
    if !llvm_tools_available() { return; }
    let dir = TestDir::new(); let source = dir.0.join("result-owned.ot");
    fs::write(&source, r#"koroche choose(ok:bool)->Result<String,String> {
        esli ok { otebis zaebis(String("hello")) }
        otebis ne_vyvez(String("oops"))
    }
    koroche flow(ok:bool)->Result<i64,String> {
        gaz scope=String("scope")
        gaz message=choose(ok) ti_pon
        bazar("{scope} {message}")
        otebis zaebis(len(message))
    }
    koroche again(r:Result<String,String>)->Result<String,String> { otebis r }
    gaz v_pol r=again(choose(true))
    razberi r {zaebis(x)=>{bazar(x)},ne_vyvez(e)=>{bazar(e)}}
    r=choose(false)
    razberi r {zaebis(x)=>{bazar(x)},ne_vyvez(e)=>{bazar(e)}}
    razberi flow(true) {zaebis(x)=>{bazar(x)},ne_vyvez(e)=>{bazar(e)}}
    razberi flow(false) {zaebis(x)=>{bazar(x)},ne_vyvez(e)=>{bazar(e)}}
    gaz a:Result<str,String> = zaebis("static")
    gaz b:Result<String,str> = ne_vyvez("static error")
    pofig choose(true)
    "#).unwrap();
    let result=Command::new(env!("CARGO_BIN_EXE_otebis")).current_dir(&dir.0).arg("pognali").arg(source).output().unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    assert_eq!(String::from_utf8_lossy(&result.stdout), "hello\noops\nscope hello\n5\noops\n");
}

#[test]
fn llvm_pozovi_loopback_get_limits_and_errors() {
    if std::env::var_os("OTEBIS_TEST_HTTP").is_none() { eprintln!("skipped optional HTTP integration test; set OTEBIS_TEST_HTTP=1"); return; }
    assert!(llvm_tools_available());
    use std::{io::{Read,Write}, net::TcpListener, thread, time::{Duration,Instant}};
    let listener=TcpListener::bind("127.0.0.1:0").unwrap();
    let address=listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let server=thread::spawn(move || {
        let deadline=Instant::now()+Duration::from_secs(30);
        let mut paths=Vec::new();
        while paths.len()<9 && Instant::now()<deadline {
            let (mut client,_)=match listener.accept(){Ok(pair)=>pair,Err(e) if e.kind()==std::io::ErrorKind::WouldBlock=>{thread::sleep(Duration::from_millis(5));continue},Err(e)=>panic!("fixture accept: {e}")};
            client.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            client.set_write_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut request=Vec::new();let mut buf=[0u8;1024];
            while !request.windows(4).any(|s|s==b"\r\n\r\n") && request.len()<8192 {
                let n=client.read(&mut buf).unwrap();if n==0{break;}request.extend_from_slice(&buf[..n]);
            }
            let request=String::from_utf8_lossy(&request);
            let parts:Vec<_>=request.lines().next().unwrap().split_whitespace().collect();
            assert_eq!(parts[0],"GET");let path=parts[1].to_owned();paths.push(path.clone());
            let response=match path.as_str(){
                "/ok"=>b"HTTP/1.1 200 OK\r\nContent-Length: 12\r\nConnection: close\r\n\r\n\xD0\x9F\xD1\x80\xD0\xB8\xD0\xB2\xD0\xB5\xD1\x82".to_vec(),
                "/empty"=>b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n".to_vec(),
                "/missing"=>b"HTTP/1.1 404 Not Found\r\nContent-Length: 6\r\nConnection: close\r\n\r\nsecret".to_vec(),
                "/redirect"=>format!("HTTP/1.1 302 Found\r\nLocation: http://{address}/must-not-follow\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").into_bytes(),
                "/nul"=>b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\na\0b".to_vec(),
                "/badutf"=>b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n\xC0\x80".to_vec(),
                "/large"=>b"HTTP/1.1 200 OK\r\nContent-Length: 1048577\r\nConnection: close\r\n\r\n".to_vec(),
                "/chunked"=>{let mut b=b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n100001\r\n".to_vec();b.extend(std::iter::repeat_n(b'x',1048577));b.extend_from_slice(b"\r\n0\r\n\r\n");b},
                "/slow"=>{thread::sleep(Duration::from_millis(5200));Vec::new()},
                other=>panic!("unexpected HTTP request path {other}"),
            };
            // Client deliberately closes on oversized/bad responses and timeout.
            let _=client.write_all(&response);
        }
        paths
    });
    let dir=TestDir::new();let source=dir.0.join("http.ot");
    let script=r#"koroche fetch(url:String)->Result<i64,String> {
        gaz payload=pozovi("GET",url) ti_pon
        bazar(payload)
        otebis zaebis(len(payload))
    }
    koroche show(method:str,url:str) {
        razberi pozovi(method,url) {zaebis(body)=>{bazar(body)} ne_vyvez(error)=>{bazar(error)}}
    }
    razberi fetch(String("http://ADDR/ok")) {zaebis(size)=>{bazar(size)} ne_vyvez(error)=>{bazar(error)}}
    show("GET","http://ADDR/empty")
    show("GET","http://ADDR/missing")
    show("GET","http://ADDR/redirect")
    show("GET","http://ADDR/nul")
    show("GET","http://ADDR/badutf")
    show("GET","http://ADDR/large")
    show("GET","http://ADDR/chunked")
    show("POST","http://ADDR/must-not-request")
    show("GET","file:///must-not-read")
    show("GET","http://username:secret@ADDR/must-not-request")
    show("GET","http://ADDR/slow")
    "#.replace("ADDR",&address.to_string());
    fs::write(&source,script).unwrap();
    let result=Command::new(env!("CARGO_BIN_EXE_otebis")).env("OTEBIS_RUSTC","__invalid_rustc_path__").current_dir(&dir.0).arg("pognali").arg(source).output().unwrap();
    assert!(result.status.success(),"{}",String::from_utf8_lossy(&result.stderr));
    let stdout=String::from_utf8_lossy(&result.stdout);
    assert_eq!(stdout,"Привет\n12\n\npozovi: HTTP status 404\npozovi: HTTP status 302\npozovi: response is not NUL-free UTF-8 text\npozovi: response is not NUL-free UTF-8 text\npozovi: response exceeds 1 MiB\npozovi: response exceeds 1 MiB\npozovi: only GET is supported\npozovi: URL must use http:// or https://\npozovi: HTTP transport failed\npozovi: request timed out\n");
    assert_eq!(server.join().unwrap(),["/ok","/empty","/missing","/redirect","/nul","/badutf","/large","/chunked","/slow"]);
}
