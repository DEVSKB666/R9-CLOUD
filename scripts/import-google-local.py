#!/usr/bin/env python3
"""One-use, loopback-only Google secret import when the browser cannot save JSON."""
import html
from http.server import BaseHTTPRequestHandler, HTTPServer
import importlib.util
import secrets
import sys
import time
from urllib.parse import parse_qs

from supabase_service import ROOT, save_private


def main():
    spec = importlib.util.spec_from_file_location('cloud_config', ROOT / 'scripts/configure-cloud.py')
    config = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(config)
    values = config.read_env()
    client_id = values.get('GOOGLE_DRIVE_CLIENT_ID', '')
    if not client_id.endswith('.apps.googleusercontent.com'):
        raise RuntimeError('Configure the public Google client ID first.')
    path = '/' + secrets.token_urlsafe(32)
    complete = False
    origin = ''

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass  # Never log submitted values or the one-use path.

        def page(self, status, content):
            body = ('<!doctype html><html><head><meta charset="utf-8">'
                    '<meta name="viewport" content="width=device-width,initial-scale=1">'
                    '<title>SampleVault local setup</title></head>'
                    '<body style="font:17px system-ui;background:#16191e;color:#eee;'
                    'max-width:680px;margin:10vh auto;padding:24px">' + content + '</body></html>').encode()
            self.send_response(status)
            self.send_header('Content-Type', 'text/html; charset=utf-8')
            self.send_header('Content-Length', str(len(body)))
            self.send_header('Cache-Control', 'no-store')
            # Preserve Origin on same-origin form POSTs; disclose no referrer externally.
            self.send_header('Referrer-Policy', 'same-origin')
            self.send_header('X-Content-Type-Options', 'nosniff')
            self.send_header('X-Frame-Options', 'DENY')
            self.send_header('Content-Security-Policy', "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'")
            self.end_headers()
            self.wfile.write(body)

        def authorized(self):
            return (not complete and secrets.compare_digest(self.path, path)
                    and self.headers.get('Host') == origin.removeprefix('http://')
                    and self.client_address[0] == '127.0.0.1')

        def do_GET(self):
            if not self.authorized():
                return self.page(404, '<p>Setup link is unavailable.</p>')
            self.page(200, '<h1>SampleVault · Local Google setup</h1>'
                      '<p>Import the existing OAuth client secret into this Mac’s backend configuration.</p>'
                      '<p>Client: <small>' + html.escape(client_id) + '</small></p>'
                      '<form method="post" autocomplete="off"><label for="secret">Google OAuth client secret</label><br>'
                      '<input id="secret" name="secret" type="password" required maxlength="1024" '
                      'autocomplete="off" spellcheck="false" style="width:90%;padding:14px;margin:16px 0">'
                      '<br><button style="padding:12px 20px">Import into local backend</button></form>'
                      '<p>This page expires in 10 minutes and closes its local server after one import.</p>')

        def do_POST(self):
            nonlocal complete
            if not self.authorized() or self.headers.get('Origin') != origin:
                return self.page(403, '<p>Request rejected.</p>')
            try:
                length = int(self.headers.get('Content-Length', '0'))
            except ValueError:
                return self.page(400, '<p>Invalid request.</p>')
            if not 1 <= length <= 8192 or self.headers.get('Content-Type', '').split(';')[0] != 'application/x-www-form-urlencoded':
                return self.page(400, '<p>Invalid form.</p>')
            try:
                fields = parse_qs(self.rfile.read(length).decode(), max_num_fields=1)
                secret = fields['secret'][0]
            except (ValueError, UnicodeError, KeyError, IndexError):
                return self.page(400, '<p>Invalid form.</p>')
            if not secret.startswith('GOCSPX-') or not 12 <= len(secret) <= 1024 or any(c not in 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_' for c in secret):
                return self.page(400, '<p>Paste the Google client secret from the OAuth client dialog.</p>')
            # Re-read to preserve a concurrently completed Owner setup.
            current = config.read_env()
            if current.get('GOOGLE_DRIVE_CLIENT_ID') != client_id:
                return self.page(409, '<p>The configured client changed. Restart setup.</p>')
            current['GOOGLE_DRIVE_CLIENT_SECRET'] = secret
            config.write_env(current)
            save_private(ROOT / 'data/cloud/setup/google-client-ready.json',
                         {'clientId': client_id, 'importedAt': int(time.time())})
            complete = True
            self.page(200, '<h1>Google client imported</h1><p>Saved privately on this Mac. No secret is displayed or logged.</p><p>You may close this tab.</p>')

    class LocalServer(HTTPServer):
        def get_request(self):
            connection, address = super().get_request()
            connection.settimeout(5)
            return connection, address

    with LocalServer(('127.0.0.1', 0), Handler) as server:
        server.timeout = 1
        origin = 'http://127.0.0.1:' + str(server.server_port)
        url = origin + path
        print(url, flush=True)
        deadline = time.monotonic() + 600
        while not complete and time.monotonic() < deadline:
            server.handle_request()
        print('Imported. Local setup server closed.' if complete else 'Expired. Local setup server closed.', flush=True)
    return 0 if complete else 1


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (RuntimeError, OSError, ValueError, KeyError):
        print('Local setup stopped; no credentials were printed.', file=sys.stderr)
        sys.exit(1)
