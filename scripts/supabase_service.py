#!/usr/bin/env python3
"""Private provisioning helpers; credentials remain in memory or mode-0600 local files."""
import base64
import json
import os
from pathlib import Path
import re
import ssl
import subprocess
import tempfile
import urllib.error
import urllib.parse
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
STATE_FILE = ROOT / 'data/cloud/setup/supabase.json'
TLS = ssl.create_default_context(cafile='/etc/ssl/cert.pem')

class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *_args, **_kwargs):
        return None

HTTP = urllib.request.build_opener(NoRedirect(), urllib.request.HTTPSHandler(context=TLS))

def cli_token():
    value = os.environ.get('SUPABASE_ACCESS_TOKEN', '')
    if not value:
        result = subprocess.run(['/usr/bin/security', 'find-generic-password', '-s', 'Supabase CLI', '-a', 'supabase', '-w'], capture_output=True, text=True, timeout=20)
        if result.returncode:
            raise RuntimeError('Sign in with the Supabase CLI first; no credentials were printed.')
        value = result.stdout.strip()
    if value.startswith('go-keyring-base64:'):
        value = base64.b64decode(value.split(':', 1)[1]).decode()
    if not re.fullmatch(r'sbp_(oauth_|v0_)?[a-f0-9]{40}', value):
        raise RuntimeError('Unexpected Supabase CLI credential format.')
    return value

def request(url, method='GET', body=None, headers=None, timeout=30):
    parsed = urllib.parse.urlparse(url)
    if parsed.scheme != 'https' or parsed.username or parsed.password:
        raise RuntimeError('Cloud setup requests require HTTPS without embedded credentials.')
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(url, data=data, method=method, headers={'Content-Type': 'application/json', **(headers or {})})
    try:
        with HTTP.open(req, timeout=timeout) as response:
            content = response.read(8*1024*1024)
            return json.loads(content) if content else None
    except urllib.error.HTTPError as error:
        # API error bodies may contain user input or credentials. Keep console output redacted.
        raise RuntimeError(f'Cloud API returned HTTP {error.code} for {parsed.path}') from None

def management(path, method='GET', body=None):
    if not path.startswith('/v1/') or '..' in path:
        raise RuntimeError('Invalid management route.')
    return request('https://api.supabase.com'+path, method, body, {'Authorization':'Bearer '+cli_token(), 'User-Agent':'SampleVault-Setup'})

def save_private(path, data):
    path = Path(path)
    if path.is_symlink() or path.parent.is_symlink():
        raise RuntimeError('Refusing a symlinked setup path.')
    path.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    descriptor, temporary = tempfile.mkstemp(prefix='.setup-', dir=path.parent)
    try:
        os.fchmod(descriptor, 0o600)
        with os.fdopen(descriptor, 'w') as output:
            json.dump(data, output, indent=2)
            output.write('\n'); output.flush(); os.fsync(output.fileno())
        os.replace(temporary, path)
    finally:
        if os.path.exists(temporary): os.unlink(temporary)

def state():
    return json.loads(STATE_FILE.read_text()) if STATE_FILE.exists() else {}
