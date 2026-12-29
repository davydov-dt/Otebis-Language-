#!/usr/bin/env python3
"""One reproducible native CPU microbenchmark; no claim about all workloads."""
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
    if args.iterations < 1 or args.repeats < 3:
        parser.error("iterations must be positive, repeats at least 3")
    rustc = os.environ.get("OTEBIS_RUSTC", "rustc")
    print(subprocess.check_output([rustc, "--version"], text=True).strip(), flush=True)
    suffix = ".exe" if os.name == "nt" else ""
    with tempfile.TemporaryDirectory(prefix="otebis-benchmark-") as temp:
        dirpath = pathlib.Path(temp)
        ot, rs = [dirpath / (binary + suffix) for binary in ("otebis", "rust")]
        subprocess.run(["cargo", "run", "--release", "--locked", "--", "soberi", "--backend", "rust", str(ROOT / "benchmarks/native.ot"), "-o", str(ot)], cwd=ROOT, check=True)
        subprocess.run([rustc, "--edition=2021", "--crate-name", "ot_program", "--crate-type", "bin", "-Copt-level=3", str(ROOT / "benchmarks/native.rs"), "-o", str(rs)], check=True)
        commands = {"Otebis": [str(ot), str(args.iterations)], "Rust": [str(rs), str(args.iterations)]}
        warmups = {label: subprocess.check_output(cmd) for label, cmd in commands.items()}
        if warmups["Otebis"] != warmups["Rust"]:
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
        print(f"Otebis / Rust ratio: {medians['Otebis'] / medians['Rust']:.3f}")
        print("One equivalent native workload; results include subprocess launch and are machine-dependent.")


if __name__ == "__main__":
    run()
