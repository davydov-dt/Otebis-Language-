#!/usr/bin/env python3
"""Compare direct LLVM Otebis with optimized Rust on one equivalent CPU workload."""
import argparse
import os
import pathlib
import statistics
import subprocess
import tempfile
import time

ROOT = pathlib.Path(__file__).resolve().parents[1]


def run():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iterations", type=int, default=15_000_000)
    parser.add_argument("--repeats", type=int, default=7)
    args = parser.parse_args()
    if not 1 <= args.iterations <= 2_000_000_000 or args.repeats < 3:
        parser.error("iterations must be 1..2,000,000,000; repeats at least 3")
    rustc = os.environ.get("OTEBIS_RUSTC", "rustc")
    print(subprocess.check_output([rustc, "--version"], text=True).strip(), flush=True)
    suffix = ".exe" if os.name == "nt" else ""
    with tempfile.TemporaryDirectory(prefix="otebis-benchmark-") as temp:
        dirpath = pathlib.Path(temp)
        ot, rs = [dirpath / (binary + suffix) for binary in ("otebis", "rust")]
        source_ot, source_rs = dirpath / "workload.ot", dirpath / "workload.rs"
        source_ot.write_text("""koroche workload(n:i64)->i64 {
    gaz v_pol state:i64 = 123456789
    kruti i in 1 itd n {
        state = (state*13+i)%%1000000007
    }
    otebis state
}
bazar(workload(%d))
""" % args.iterations, encoding="utf-8")
        source_rs.write_text("""fn workload(n:i64)->i64 {
    let mut state=123456789i64;
    for i in 1..=n { state=(state*13+i)%%1000000007; }
    state
}
fn main(){println!("{}",workload(%d));}
""" % args.iterations, encoding="utf-8")
        native_env = dict(os.environ, OTEBIS_RUSTC="__invalid_rustc_path__")
        subprocess.run(["cargo", "run", "--release", "--locked", "--", "soberi", "--backend", "llvm", str(source_ot), "-o", str(ot)], cwd=ROOT, env=native_env, check=True)
        subprocess.run([rustc, "--edition=2021", "--crate-name", "ot_program", "--crate-type", "bin", "-Copt-level=3", str(source_rs), "-o", str(rs)], check=True)
        commands = {"Otebis direct LLVM": [str(ot)], "Rust": [str(rs)]}
        warmups = {label: subprocess.check_output(cmd) for label, cmd in commands.items()}
        if warmups["Otebis direct LLVM"] != warmups["Rust"]:
            raise RuntimeError(f"different output: {warmups!r}")
        samples = {label: [] for label in commands}
        for trial in range(args.repeats):
            # Alternate order to avoid a simple warm/cache bias.
            labels = list(commands) if trial % 2 == 0 else list(reversed(commands))
            for label in labels:
                start = time.perf_counter_ns()
                output = subprocess.check_output(commands[label])
                elapsed = (time.perf_counter_ns() - start) / 1e6
                if output != warmups[label]:
                    raise RuntimeError(f"unstable output: {label}")
                samples[label].append(elapsed)
        medians = {label: statistics.median(values) for label, values in samples.items()}
        print(f"Iterations: {args.iterations:,}; repetitions: {args.repeats}; result: {warmups['Rust'].decode().strip()}")
        for label, median in medians.items():
            print(f"{label}: median {median:.3f} ms; min {min(samples[label]):.3f} ms; max {max(samples[label]):.3f} ms")
        print(f"Otebis / Rust ratio: {medians['Otebis direct LLVM'] / medians['Rust']:.3f}")
        print("One equivalent native workload; results include subprocess launch and are machine-dependent.")


if __name__ == "__main__":
    run()
