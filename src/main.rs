use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

fn source_to_rust(path: &Path) -> Result<String, String> {
    let source = fs::read_to_string(path)
        .map_err(|error| format!("ne_vyvez: cannot read {}: {error}", path.display()))?;
    otebis::lower::lower(&source)
        .map_err(|error| otebis::diagnostics::format_error(path, &source, &error))
}

fn source_to_llvm(path: &Path) -> Result<String, String> {
    let source = fs::read_to_string(path)
        .map_err(|error| format!("ne_vyvez: cannot read {}: {error}", path.display()))?;
    otebis::llvm::emit_llvm(&source)
        .map_err(|error| otebis::diagnostics::format_error(path, &source, &error))
}

fn help() {
    println!("otebis {}\n\nUsage: otebis <command>\n\n  Default backend: LLVM (direct native code). Select --backend rust for compatibility.\n  soberi <file.ot> [-o PATH] [--backend rust|llvm] [--debug]   Build a native executable\n  pognali <file.ot> [-- args...]   Build and run a native executable\n  prover <file.ot> [--backend rust|llvm]  Type-check without linking or running\n  emit / emit-llvm <file.ot>   Print directly generated LLVM IR\n  emit-rust <file.ot>   Print the generated Rust compatibility source\n  --version        Display compiler version\n  --help           Show this help", otebis::VERSION);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Backend { Rust, Llvm }
fn backend_name(value: &OsString) -> Result<Backend, String> {
    match value.to_str() { Some("rust") => Ok(Backend::Rust), Some("llvm") => Ok(Backend::Llvm), _ => Err("ne_vyvez: backend must be rust or llvm".into()) }
}
fn build_args(args: &[OsString]) -> Result<(PathBuf, PathBuf, bool, Backend), String> {
    let mut input = None;
    let mut output = None;
    let mut debug = false;
    let mut backend = None;
    let mut at = 0;
    while at < args.len() {
        match args[at].to_str() {
            Some("-o" | "--output") if output.is_none() => {
                at += 1;
                output = Some(PathBuf::from(args.get(at).ok_or_else(|| "ne_vyvez: missing output path".to_owned())?));
            }
            Some("--debug") => debug = true,
            Some("--backend") if backend.is_none() => {
                at += 1; backend = Some(backend_name(args.get(at).ok_or_else(|| "ne_vyvez: missing backend name".to_owned())?)?);
            }
            _ if input.is_none() && !args[at].to_string_lossy().starts_with('-') => input = Some(PathBuf::from(&args[at])),
            _ => return Err(format!("ne_vyvez: unexpected build argument `{}`", args[at].to_string_lossy())),
        }
        at += 1;
    }
    let input = input.ok_or_else(|| "Usage: otebis soberi <file.ot> [-o PATH] [--backend rust|llvm] [--debug]".to_owned())?;
    let output = match output { Some(path) => path, None => otebis::backend::default_output(&input)? };
    Ok((input, output, debug, backend.unwrap_or(Backend::Llvm)))
}

fn compile(input: &Path, output: &Path, debug: bool, backend: Backend) -> Result<(), String> {
    match backend {
        Backend::Rust => otebis::backend::compile(input, &source_to_rust(input)?, output, debug),
        Backend::Llvm => otebis::llvm::toolchain::compile(input, &source_to_llvm(input)?, output, debug),
    }
}

fn check_args(args: &[OsString]) -> Result<(PathBuf, Backend), String> {
    let mut input = None; let mut backend = None; let mut at = 0;
    while at < args.len() {
        if args[at] == "--backend" && backend.is_none() {
            at += 1; backend = Some(backend_name(args.get(at).ok_or_else(|| "ne_vyvez: missing backend name".to_owned())?)?);
        } else if input.is_none() && !args[at].to_string_lossy().starts_with('-') { input = Some(PathBuf::from(&args[at])); }
        else { return Err("Usage: otebis prover <file.ot> [--backend rust|llvm]".into()); }
        at += 1;
    }
    Ok((input.ok_or_else(|| "Usage: otebis prover <file.ot> [--backend rust|llvm]".to_owned())?, backend.unwrap_or(Backend::Llvm)))
}

fn dispatch(args: Vec<OsString>) -> Result<ExitCode, String> {
    let Some(command) = args.first().and_then(|s| s.to_str()) else {
        help();
        return Ok(ExitCode::SUCCESS);
    };
    match command {
        "--version" | "-V" => println!("otebis {}", otebis::VERSION),
        "--help" | "-h" | "help" => help(),
        "soberi" | "build" => {
            let (input, output, debug, backend) = build_args(&args[1..])?;
            compile(&input, &output, debug, backend)?;
            println!("zaebis: {}", output.display());
        }
        "pognali" | "run" => {
            let separator = args.iter().position(|a| a == "--").unwrap_or(args.len());
            let (input, output, debug, backend) = build_args(&args[1..separator])?;
            compile(&input, &output, debug, backend)?;
            let program = fs::canonicalize(&output).map_err(|e| format!("ne_vyvez: cannot resolve {}: {e}", output.display()))?;
            let mut child = Command::new(program);
            if separator < args.len() { child.args(&args[separator + 1..]); }
            let status = child.status().map_err(|e| format!("ne_vyvez: failed to run native executable: {e}"))?;
            return Ok(ExitCode::from(status.code().and_then(|code| u8::try_from(code).ok()).unwrap_or(1)));
        }
        "prover" | "check" => {
            let (input, backend) = check_args(&args[1..])?;
            match backend {
                Backend::Rust => otebis::backend::check(&input, &source_to_rust(&input)?)?,
                Backend::Llvm => otebis::llvm::toolchain::check(&source_to_llvm(&input)?)?,
            }
            println!("zaebis: {} checked", input.display());
        }
        "emit" | "emit-llvm" => {
            if args.len() != 2 { return Err("Usage: otebis emit-llvm <file.ot>".into()); }
            print!("{}", source_to_llvm(Path::new(&args[1]))?);
        }
        "emit-rust" => {
            if args.len() != 2 { return Err("Usage: otebis emit-rust <file.ot>".into()); }
            print!("{}", source_to_rust(Path::new(&args[1]))?);
        }
        _ => return Err(format!("ne_vyvez: unknown command `{command}`; run `otebis --help`")),
    }
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    match dispatch(env::args_os().skip(1).collect()) {
        Ok(status) => status,
        Err(error) => { eprintln!("{error}"); ExitCode::FAILURE }
    }
}
