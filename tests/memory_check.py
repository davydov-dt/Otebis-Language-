#!/usr/bin/env python3
"""Linux x86-64: instrument Otebis LLVM IR with ASan and account for all own malloc/free.
Uses GNU linker wrapping and disables LSan (which needs ptrace in some sandboxes).
Run with installed LLVM opt/llc and a C compiler with ASan runtime.
"""
import os
import pathlib
import subprocess
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[1]

def run_case(source,expected):
    opt = os.getenv('OTEBIS_LLVM_OPT', 'opt')
    llc = os.getenv('OTEBIS_LLVM_LLC', 'llc')
    cc = os.getenv('OTEBIS_CC', 'cc')
    ir = subprocess.check_output(['cargo', 'run', '--locked', '--quiet', '--', 'emit-llvm', str(ROOT/'tests'/source)], cwd=ROOT, text=True)
    ir = 'target triple = \"x86_64-pc-linux-gnu\"\n' + '\n'.join(line[:-1] + 'sanitize_address {' if line.startswith('define ') and line.endswith('{') else line for line in ir.splitlines()) + '\n'
    with tempfile.TemporaryDirectory(prefix='otebis-asan-') as tmp:
        work = pathlib.Path(tmp)
        (work/'test.ll').write_text(ir)
        for level in ('O0', 'O3'):
            instrumented = work/f'instrumented-{level}.ll'
            obj = work/f'native-{level}.o'
            exe = work/f'check-{level}'
            passes = 'asan' if level == 'O0' else 'default<O3>,asan'
            subprocess.run([opt, '-passes='+passes, '-S', work/'test.ll', '-o', instrumented], check=True)
            if '__asan_report_' not in instrumented.read_text():
                raise RuntimeError('ASan instrumentation was not inserted')
            subprocess.run([llc, '-filetype=obj', '-relocation-model=pic', '-'+level.replace('O','O='), instrumented, '-o', obj], check=True)
            subprocess.run([cc, '-fsanitize=address', '-no-pie', obj, ROOT/'tests/alloc_tracker.c', '-Wl,--wrap=malloc,--wrap=free,--wrap=realloc', '-o', exe], check=True)
            env = dict(os.environ, ASAN_OPTIONS='detect_leaks=0:halt_on_error=1')
            out = subprocess.run([exe], env=env, capture_output=True, text=True)
            if out.returncode:
                raise RuntimeError(f'ASan/accounting failed at {level}: {out.stderr}')
            if out.stdout != expected + '\n' or 'zero live at exit' not in out.stderr:
                raise RuntimeError(f'unexpected stress output: {out.stdout!r} {out.stderr!r}')
            print(f'{source} {level}: {out.stdout.strip()}; {out.stderr.strip()}')

if __name__ == '__main__':
    run_case('ownership_stress.ot','31')
    run_case('result_stress.ot','145000')
