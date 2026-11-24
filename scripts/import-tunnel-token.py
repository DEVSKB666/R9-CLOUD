#!/usr/bin/env python3
"""One-use loopback receiver for a copied connector command; never execute or echo it."""
import argparse
import base64
import json
import os
from pathlib import Path
import re
import secrets
import sys
import time
from http.server import BaseHTTPRequestHandler, HTTPServer
from urllib.parse import parse_qs

p = argparse.ArgumentParser()
p.add_argument('--output', required=True)
p.add_argument('--account', required=True)
p.add_argument('--tunnel', required=True)
p.add_argument('--serve', action='store_true')
a = p.parse_args()
target = Path(a.output).expanduser()
if target.exists() or target.is_symlink():
    sys.exit('Private token file already exists; refusing to replace it')

def save(raw):
    if len(raw) > 16384:
        raise ValueError('Input too large')
    m = re.search(r'(?:--token(?:=|\s+)|service\s+install\s+)([A-Za-z0-9_+/=.\-]{64,8192})', raw)
    if not m:
        raise ValueError('No connector token found')
    token = m.group(1)
    try:
        value = json.loads(base64.b64decode(token + '=' * (-len(token) % 4), altchars=b'-_', validate=True))
        if value.get('a') != a.account or value.get('t') != a.tunnel or not value.get('s'):
            raise ValueError()
    except Exception:
        raise ValueError('Token does not match the selected account and tunnel') from None
    target.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    fd = os.open(target, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(fd, 'w') as f:
        f.write(token + '\n')

if not a.serve:
    try:
        save(sys.stdin.read(16385))
    except ValueError as e:
        sys.exit(str(e) + '; nothing saved')
    print('Saved private tunnel token; no token displayed')
else:
    route = '/' + secrets.token_urlsafe(32)
    done = False
    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass
        def reply(self, status, content):
            body = content.encode('utf-8')
            self.send_response(status)
            self.send_header('Content-Type', 'text/html; charset=utf-8')
            self.send_header('Content-Length', str(len(body)))
            self.send_header('Cache-Control', 'no-store')
            self.send_header('Referrer-Policy', 'same-origin')
            self.send_header('Content-Security-Policy', "default-src 'none'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'")
            self.end_headers()
            self.wfile.write(body)
        def do_GET(self):
            if self.path != route or self.headers.get('Host') != origin.split('//')[1]:
                return self.reply(404, 'Not found')
            self.reply(200, '<!doctype html><meta charset="utf-8"><title>SampleVault private connector setup</title><h1>SampleVault connector</h1><p>วางคำสั่ง connector ที่คัดลอกจาก Cloudflare ระบบจะบันทึกเฉพาะ token แบบ private โดยไม่รันคำสั่ง</p><form method="post"><label>Copied connector command <input name="command" type="password" autocomplete="off" required size="60"></label><button>Save private token</button></form>')
        def do_POST(self):
            global done
            same_origin = self.headers.get('Origin') == origin or (self.headers.get('Origin') in (None, 'null') and self.headers.get('Sec-Fetch-Site') == 'same-origin')
            if self.path != route or not same_origin or self.headers.get('Host') != origin.split('//')[1]:
                return self.reply(403, 'Forbidden')
            try:
                length = int(self.headers.get('Content-Length', '0'))
                if not 0 < length <= 16384:
                    raise ValueError('Invalid request size')
                data = parse_qs(self.rfile.read(length).decode('utf-8'), max_num_fields=2)
                save(data.get('command', [''])[0])
            except (ValueError, OSError):
                return self.reply(400, 'The connector command was not accepted; no token displayed. Check the account/tunnel and try again.')
            done = True
            self.reply(200, '<!doctype html><meta charset="utf-8"><title>Saved private connector token</title><h1>Saved private connector token</h1><p>The receiver is closing. No token was displayed.</p>')
    with HTTPServer(('127.0.0.1', 0), Handler) as server:
        origin = 'http://127.0.0.1:' + str(server.server_port)
        print(origin + route, flush=True)
        server.timeout = 1
        deadline = time.monotonic() + 600
        while not done and time.monotonic() < deadline:
            server.handle_request()
    print('Private connector receiver closed', flush=True)
