#!/usr/bin/env python3
"""Configure backend credentials privately, or print a redacted readiness report."""
import argparse
import getpass
import json
import os
from pathlib import Path
import tempfile
import uuid
from urllib.parse import urlparse

ROOT = Path(__file__).resolve().parents[1]
ENV = ROOT / '.env'
FIELDS = [
    ('SUPABASE_URL', 'Supabase project URL', False),
    ('SUPABASE_PUBLIC_KEY', 'Supabase publishable (or anon) key', False),
    ('SUPABASE_SECRET_KEY', 'Supabase secret (or service_role) key — backend only', True),
    ('DATABASE_URL', 'Supabase PostgreSQL connection URI (leave blank to keep local SQLite)', True),
    ('OWNER_USER_ID', 'Owner user UUID from Supabase Auth', False),
    ('GOOGLE_DRIVE_CLIENT_ID', 'Google Web OAuth client ID', False),
    ('GOOGLE_DRIVE_CLIENT_SECRET', 'Google OAuth client secret — backend only', True),
]

def read_env():
    result = {}
    if ENV.is_symlink():
        raise SystemExit('Refusing a symlinked .env file.')
    if ENV.exists():
        for line in ENV.read_text().splitlines():
            if line.strip() and not line.lstrip().startswith('#') and '=' in line:
                key, value = line.split('=', 1)
                result[key.strip()] = value.strip().strip('"').strip("'")
    return result

def write_env(values):
    values.setdefault('BIND_ADDR', '127.0.0.1:8787')
    values.setdefault('PUBLIC_API_URL', 'http://127.0.0.1:8787')
    values.setdefault('CLOUD_DATA_DIR', 'data/cloud')
    values.setdefault('DATABASE_URL', 'sqlite://data/server.sqlite?mode=rwc')
    values.setdefault('GOOGLE_DRIVE_REDIRECT_URI', values['PUBLIC_API_URL'].rstrip('/') + '/v1/oauth/google/callback')
    values['ENABLE_BILLING'] = 'false'
    # dotenv single quotes preserve literal dollars and punctuation without shell expansion.
    def quote(value):
        if "'" in value:
            return '"' + value.replace('\\', '\\\\').replace('"', '\\"').replace('$', '\\$') + '"'
        return "'" + value + "'"
    content = '# Backend only. Created by scripts/configure-cloud.py. Do not commit.\n'
    content += ''.join(key + '=' + quote(value) + '\n' for key, value in values.items())
    descriptor, temporary = tempfile.mkstemp(prefix='.cloud-config-', dir=ROOT)
    try:
        os.fchmod(descriptor, 0o600)
        with os.fdopen(descriptor, 'w') as output:
            output.write(content)
            output.flush()
            os.fsync(output.fileno())
        os.replace(temporary, ENV)
    finally:
        if os.path.exists(temporary):
            os.unlink(temporary)


def import_google_client(path, values):
    path = Path(path).expanduser()
    if path.stat().st_size > 100 * 1024:
        raise SystemExit('Google OAuth JSON is unexpectedly large.')
    try:
        client = json.loads(path.read_text())['web']
    except (ValueError, KeyError, TypeError):
        raise SystemExit('Choose the JSON downloaded for a Google Web application OAuth client.')
    client_id = client.get('client_id', '')
    secret = client.get('client_secret', '')
    if not isinstance(client_id, str) or not client_id.endswith('.apps.googleusercontent.com') or not isinstance(secret, str) or not secret or len(secret) > 1024:
        raise SystemExit('Invalid Google OAuth client JSON.')
    if any(char in (client_id + secret) for char in ('\n', '\r', '\0')):
        raise SystemExit('Invalid Google OAuth credential characters.')
    redirect = values.get('GOOGLE_DRIVE_REDIRECT_URI', values.get('PUBLIC_API_URL', 'http://127.0.0.1:8787').rstrip('/') + '/v1/oauth/google/callback')
    if redirect not in client.get('redirect_uris', []):
        raise SystemExit('Add this authorized redirect URI to the Web OAuth client first: ' + redirect)
    values['GOOGLE_DRIVE_CLIENT_ID'] = client_id
    values['GOOGLE_DRIVE_CLIENT_SECRET'] = secret
    values['GOOGLE_DRIVE_REDIRECT_URI'] = redirect
    write_env(values)

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--google-client', help='Import a Google Web OAuth client JSON locally; never prints credentials')
    parser.add_argument('--check', action='store_true', help='Read-only, no secret values are printed')
    args = parser.parse_args()
    values = read_env()
    if args.google_client:
        import_google_client(args.google_client, values)
        print('Google Web OAuth client imported privately. Restart the backend, then connect Drive as Owner.')
        return
    if args.check:
        for key, _, _ in FIELDS:
            configured = bool(os.environ.get(key) or values.get(key))
            print(f'{key}: {"configured" if configured else "missing"}')
        db = os.environ.get('DATABASE_URL', values.get('DATABASE_URL', 'sqlite://data/server.sqlite?mode=rwc'))
        print('Database mode: ' + ('PostgreSQL' if db.startswith('postgres') else 'local SQLite'))
        print('Stripe: disabled')
        return
    print('Values are entered locally. Existing values stay unchanged when input is blank.')
    print('Create a Google Web OAuth client with this authorized redirect URI:')
    print('http://127.0.0.1:8787/v1/oauth/google/callback')
    print('Enable Drive API and grant drive.readonly + drive.file during browser authorization.')
    for key, label, secret in FIELDS:
        prompt = f'{label}' + (' [configured]' if values.get(key) else '') + ': '
        value = (getpass.getpass(prompt) if secret else input(prompt)).strip()
        if '\n' in value or '\r' in value or '\0' in value:
            raise SystemExit('Invalid multiline value.')
        if value:
            values[key] = value
    if values.get('SUPABASE_URL'):
        parsed = urlparse(values['SUPABASE_URL'])
        if parsed.scheme != 'https' or not parsed.hostname or parsed.username or parsed.password or parsed.query or parsed.fragment or parsed.path not in ('', '/'):
            raise SystemExit('Supabase URL must be an HTTPS project origin.')
    if values.get('OWNER_USER_ID'):
        uuid.UUID(values['OWNER_USER_ID'])
    if values.get('DATABASE_URL') and not values['DATABASE_URL'].startswith(('postgresql://', 'postgres://', 'sqlite://')):
        raise SystemExit('Use a PostgreSQL or SQLite connection URI.')
    write_env(values)
    print('Saved .env privately (0600). Restart the backend; then sign in with Google and connect Drive in Owner console.')

if __name__ == '__main__':
    main()
