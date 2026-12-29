//! Native backend: invoke rustc without a shell or additional runtime dependency.
use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn default_output(input: &Path) -> Result<PathBuf, String> {
    let mut name = input.file_stem().ok_or_else(|| "ne_vyvez: source file has no name".to_owned())?.to_os_string();
    name.push(env::consts::EXE_SUFFIX);
    Ok(Path::new("otebis-out").join(name))
}

fn mkdir_parent(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|error| format!("ne_vyvez: cannot create {}: {error}", parent.display()))?;
    }
    Ok(())
}

fn prevent_source_overwrite(input: &Path, output: &Path) -> Result<(), String> {
    if input == output || fs::canonicalize(input).ok().zip(fs::canonicalize(output).ok()).is_some_and(|(a,b)| a == b) {
        return Err("ne_vyvez: output would overwrite the source file".into());
    }
    Ok(())
}

/// Produce a native executable at `output`. Rustc performs semantic, borrow and
/// type checking. Failed generated source is kept for precise backend debugging.
pub fn compile(input: &Path, source: &str, output: &Path, debug: bool) -> Result<(), String> {
    prevent_source_overwrite(input, output)?;
    mkdir_parent(output)?;
    let parent = output.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e| e.to_string())?.as_nanos();
    let work = parent.join(format!(".otebis-{}-{nonce}", std::process::id()));
    fs::create_dir(&work).map_err(|e| format!("ne_vyvez: cannot create compiler workspace: {e}"))?;
    let generated = work.join("generated.ot.rs");
    fs::write(&generated, source).map_err(|e| format!("ne_vyvez: cannot write Rust source: {e}"))?;

    let compiler = env::var_os("OTEBIS_RUSTC").unwrap_or_else(|| OsString::from("rustc"));
    let status = Command::new(compiler)
        .args(["--edition=2021", "--crate-name", "ot_program", "--crate-type", "bin"])
        .arg(if debug { "-Copt-level=0" } else { "-Copt-level=3" })
        .arg(&generated).arg("-o").arg(output).status();
    match status {
        Ok(status) if status.success() => {
            // Only remove the one temporary file and directory created above.
            let _ = fs::remove_file(&generated);
            let _ = fs::remove_dir(&work);
            Ok(())
        }
        Ok(status) => Err(format!("ne_vyvez: native compilation failed ({status}). Generated Rust: {}. Source lines match {}, but Rust columns may differ.", generated.display(), input.display())),
        Err(error) => Err(format!("ne_vyvez: failed to start rustc: {error}. Install the Rust toolchain or set OTEBIS_RUSTC to a compatible compiler. Generated Rust: {}", generated.display())),
    }
}
