#!/usr/bin/env python3
"""Loopback-only HTTP/HTTPS fixture, ASan and allocation accounting for native pozovi.
Requires Linux x86-64, GNU linker, LLVM tools, libcurl development files, OpenSSL,
and a C compiler with ASan runtime. No external network destinations are used.
"""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import os
import pathlib
import ssl
import subprocess
import tempfile
import threading

ROOT=pathlib.Path(__file__).resolve().parents[1]
class Fixture(BaseHTTPRequestHandler):
    def log_message(self,*args): pass
    def do_GET(self):
        if self.path=='/ok': status,body=200,b'hello'
        elif self.path=='/not-found': status,body=404,b'private error body'
        elif self.path=='/binary': status,body=200,b'\x00'
        elif self.path=='/growth': status,body=200,b'x'*32768
        else: raise AssertionError(f'unexpected path {self.path}')
        self.send_response(status);self.send_header('Content-Length',str(len(body)));self.end_headers()
        self.wfile.write(body)

def serve(server):
    thread=threading.Thread(target=server.serve_forever,daemon=True);thread.start();return thread

def run():
    opt=os.getenv('OTEBIS_LLVM_OPT','opt'); llc=os.getenv('OTEBIS_LLVM_LLC','llc');cc=os.getenv('OTEBIS_CC','cc')
    with tempfile.TemporaryDirectory(prefix='otebis-http-asan-') as tmp:
        work=pathlib.Path(tmp)
        subprocess.run(['openssl','req','-x509','-newkey','rsa:2048','-nodes','-days','1','-subj','/CN=localhost','-addext','subjectAltName=IP:127.0.0.1','-keyout',work/'key.pem','-out',work/'cert.pem'],check=True,capture_output=True)
        http=ThreadingHTTPServer(('127.0.0.1',0),Fixture);https=ThreadingHTTPServer(('127.0.0.1',0),Fixture)
        context=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER);context.load_cert_chain(work/'cert.pem',work/'key.pem');https.socket=context.wrap_socket(https.socket,server_side=True)
        threads=[serve(http),serve(https)]
        try:
            source=work/'fixture.ot'
            source.write_text('''koroche get(url:String)->Result<String,String> {
    gaz local=String("scope")
    gaz body=pozovi(String("GET"),url) ti_pon
    otebis zaebis(body+local)
}
koroche status(url:str)->i64 {
    razberi pozovi("GET",url) {
        zaebis(body)=>{ otebis len(body) }
        ne_vyvez(error)=>{ otebis -1 }
    }
}
kruti i in 1 itd 32 {
    razberi get(String("http://HTTP/ok")) {zaebis(body)=>{pofig len(body)} ne_vyvez(error)=>{pizdec(error)}}
    razberi get(String("http://HTTP/not-found")) {zaebis(body)=>{pizdec(body)} ne_vyvez(error)=>{pofig len(error)}}
    pofig pozovi("GET","http://HTTP/binary")
    pofig pozovi("BAD","http://HTTP/never")
    pofig pozovi("GET","http://HTTP/growth")
}
bazar(status("http://HTTP/growth"))
razberi pozovi("GET","https://HTTPS/ok") {zaebis(body)=>{pizdec("unexpected trusted self-signed TLS") } ne_vyvez(error)=>{bazar(error)}}
'''.replace('HTTP/',f'127.0.0.1:{http.server_port}/').replace('HTTPS/',f'127.0.0.1:{https.server_port}/'))
            ir=subprocess.check_output(['cargo','run','--locked','--quiet','--','emit-llvm',str(source)],cwd=ROOT,text=True)
            ir='target triple = "x86_64-pc-linux-gnu"\n'+'\n'.join(line[:-1]+'sanitize_address {' if line.startswith('define ') and line.endswith('{') else line for line in ir.splitlines())+'\n'
            (work/'test.ll').write_text(ir)
            for level in ('O0','O3'):
                instrumented=work/f'{level}.ll';native=work/f'{level}.o';runtime=work/f'http-{level}.o';exe=work/f'check-{level}'
                passes='asan' if level=='O0' else 'default<O3>,asan'
                subprocess.run([opt,'-passes='+passes,'-S',work/'test.ll','-o',instrumented],check=True)
                if '__asan_report_' not in instrumented.read_text():raise RuntimeError('missing ASan instrumentation')
                subprocess.run([llc,'-filetype=obj','-relocation-model=pic','-O='+level[-1],instrumented,'-o',native],check=True)
                subprocess.run([cc,'-fsanitize=address','-fno-builtin','-Wall','-Wextra','-Werror','-std=c11','-'+level,'-c',ROOT/'src/llvm/http_runtime.c','-o',runtime],check=True)
                subprocess.run([cc,'-fsanitize=address','-no-pie',native,runtime,ROOT/'tests/alloc_tracker.c','-lcurl','-Wl,--wrap=malloc,--wrap=free,--wrap=realloc','-o',exe],check=True)
                result=subprocess.run([exe],env=dict(os.environ,ASAN_OPTIONS='detect_leaks=0:halt_on_error=1'),capture_output=True,text=True,timeout=60)
                if result.returncode or result.stdout!='32768\npozovi: HTTP transport failed\n' or 'zero live at exit' not in result.stderr:
                    raise RuntimeError(f'{level}: {result.returncode} {result.stdout!r} {result.stderr!r}')
                print(f'{level}: GET/error/size/invalid UTF-8/early-return/self-signed TLS rejection; {result.stderr.strip()}')
        finally:
            for server in (http,https):server.shutdown();server.server_close()
            for thread in threads: thread.join()
if __name__=='__main__': run()
