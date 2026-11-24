#!/usr/bin/env python3
"""One-use loopback form for scoped R2 S3 credentials. Never logs credential values."""
import argparse
from http.server import BaseHTTPRequestHandler, HTTPServer
import json, os, re, secrets, time
from pathlib import Path
from urllib.parse import parse_qs

parser=argparse.ArgumentParser()
parser.add_argument('--output',required=True)
args=parser.parse_args()
target=Path(args.output).expanduser()
if target.exists() or target.is_symlink():
    raise SystemExit('Refusing to replace an existing credential file')
route='/'+secrets.token_urlsafe(32)
done=False
class Handler(BaseHTTPRequestHandler):
    def log_message(self,*_args): pass
    def reply(self,status,content):
        body=content.encode()
        self.send_response(status)
        for key,value in {'Content-Type':'text/html; charset=utf-8','Content-Length':str(len(body)),'Cache-Control':'no-store','Referrer-Policy':'same-origin','Content-Security-Policy':"default-src 'none'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'"}.items(): self.send_header(key,value)
        self.end_headers();self.wfile.write(body)
    def allowed(self): return self.path==route and self.headers.get('Host')==origin.split('//')[1]
    def do_GET(self):
        if not self.allowed():return self.reply(404,'Not found')
        self.reply(200,'<!doctype html><meta charset="utf-8"><title>SampleVault private cache setup</title><h1>Private R2 cache credentials</h1><p>Only the scoped SampleVault cache S3 key is accepted. No token is printed or executed.</p><form method="post"><p><label>Access Key ID <input name="access" type="password" autocomplete="off" required size="70"></label></p><p><label>Secret Access Key <input name="secret" type="password" autocomplete="off" required size="70"></label></p><button>Save private cache credentials</button></form>')
    def do_POST(self):
        global done
        same=self.headers.get('Origin')==origin or (self.headers.get('Origin') in (None,'null') and self.headers.get('Sec-Fetch-Site')=='same-origin')
        if not self.allowed() or not same:return self.reply(403,'Forbidden')
        try:
            n=int(self.headers.get('Content-Length','0'))
            if not 0<n<=2048:raise ValueError()
            fields=parse_qs(self.rfile.read(n).decode(),max_num_fields=2)
            access=fields['access'][0].strip();secret=fields['secret'][0].strip()
            if not re.fullmatch('[a-fA-F0-9]{32}',access) or not re.fullmatch('[a-fA-F0-9]{64}',secret):raise ValueError()
            target.parent.mkdir(parents=True,exist_ok=True,mode=0o700)
            fd=os.open(target,os.O_WRONLY|os.O_CREAT|os.O_EXCL,0o600)
            with os.fdopen(fd,'w') as output:json.dump({'access':access,'secret':secret},output);output.flush();os.fsync(output.fileno())
        except (ValueError,KeyError,OSError):return self.reply(400,'Invalid credential format or destination; no credentials displayed.')
        done=True;self.reply(200,'<!doctype html><title>Saved private cache credentials</title><h1>Saved private cache credentials</h1><p>Receiver is closing. No credentials displayed.</p>')
with HTTPServer(('127.0.0.1',0),Handler) as server:
    origin='http://127.0.0.1:'+str(server.server_port)
    print(origin+route,flush=True);server.timeout=1;deadline=time.monotonic()+600
    while not done and time.monotonic()<deadline:server.handle_request()
print('Private cache receiver closed')
