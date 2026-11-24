#!/usr/bin/env python3
"""Create/sign in the configured app Owner privately on this Mac (not dashboard login)."""
import getpass
import importlib.util
import json
from pathlib import Path
import shlex
import sqlite3
import subprocess
import sys
import time
import uuid

from supabase_service import request, save_private, state

ROOT = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location('cloud_config', ROOT / 'scripts/configure-cloud.py')
config = importlib.util.module_from_spec(spec)
spec.loader.exec_module(config)


def keychain_save(account, value):
    # stdin keeps credentials out of process arguments and terminal history.
    executable = ROOT / 'target/debug/samplevault'
    command = ['add-generic-password', '-U', '-s', 'studio.samplevault.desktop',
               '-a', account, '-w', value]
    if executable.is_file():
        command += ['-T', str(executable)]
    result = subprocess.run(['/usr/bin/security', '-i'],
                            input=shlex.join(command) + '\n', text=True,
                            capture_output=True, timeout=60)
    if result.returncode or 'SecKeychain' in result.stderr:
        raise RuntimeError('macOS Keychain could not save the app session. Sign in inside the app instead.')


def main():
    if not sys.stdin.isatty():
        raise RuntimeError('Run this setup in your own Terminal. Never send your password in chat.')
    values = config.read_env()
    base = values.get('SUPABASE_URL', '')
    if not base or not values.get('SUPABASE_SECRET_KEY') or not values.get('SUPABASE_PUBLIC_KEY'):
        raise RuntimeError('Configure Supabase first.')
    admin = {'apikey': values['SUPABASE_SECRET_KEY']}
    if values['SUPABASE_SECRET_KEY'].startswith('eyJ'):
        admin['Authorization'] = 'Bearer ' + values['SUPABASE_SECRET_KEY']
    default_email = state().get('ownerEmail', '')
    print('SampleVault app Owner setup — separate from your Supabase dashboard account.')
    email = input('Owner email' + (f' [{default_email}]' if default_email else '') + ': ').strip() or default_email
    if '@' not in email or len(email) > 320 or any(c in email for c in '\r\n\0'):
        raise RuntimeError('Enter a valid email address.')
    # Only the configured Owner can be reused; never change another user's password.
    existing = request(base + '/auth/v1/admin/users?page=1&per_page=1000', headers=admin).get('users', [])
    user = next((u for u in existing if u.get('email', '').lower() == email.lower()), None)
    if user:
        configured = values.get('OWNER_USER_ID')
        if configured and configured != user['id']:
            raise RuntimeError('This email does not match the configured Owner. No account was changed.')
        password = getpass.getpass('Existing app password (hidden): ')
    else:
        password = getpass.getpass('Create an app password, at least 12 characters (hidden): ')
        if len(password) < 12 or len(password) > 4096:
            raise RuntimeError('Use a password between 12 and 4096 characters.')
        if password != getpass.getpass('Confirm app password (hidden): '):
            raise RuntimeError('Passwords do not match. Nothing was created.')
        user = request(base + '/auth/v1/admin/users', 'POST',
                       {'email': email, 'password': password, 'email_confirm': True}, admin)
        # Persist immediately so retrying after a network failure keeps the same Owner.
        values['OWNER_USER_ID'] = str(uuid.UUID(user['id']))
        config.write_env(values)
    tokens = request(base + '/auth/v1/token?grant_type=password', 'POST',
                     {'email': email, 'password': password}, {'apikey': values['SUPABASE_PUBLIC_KEY']})
    del password
    owner = str(uuid.UUID(tokens['user']['id']))
    if owner != user['id']:
        raise RuntimeError('Authenticated account mismatch.')
    values['OWNER_USER_ID'] = owner
    config.write_env(values)
    library = Path.home() / 'Library/Application Support/studio.samplevault.desktop/library.sqlite'
    if library.exists() and not library.is_symlink():
        with sqlite3.connect(library) as db:
            row = db.execute("SELECT value FROM settings WHERE key='app_settings'").fetchone()
            settings = json.loads(row[0]) if row else {}
            settings.update(apiUrl=values['PUBLIC_API_URL'], supabaseUrl=base,
                            supabaseAnonKey=values['SUPABASE_PUBLIC_KEY'])
            db.execute("INSERT INTO settings(key,value) VALUES('app_settings',?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                       (json.dumps(settings),))
            db.execute("DELETE FROM settings WHERE key='remote_catalog_cursor'")
    keychain_save('access_token', tokens['access_token'])
    keychain_save('refresh_token', tokens['refresh_token'])
    keychain_save('token_expiry', str(int(time.time()) + int(tokens.get('expires_in', 3600)) - 60))
    save_private(ROOT / 'data/cloud/setup/owner-ready.json',
                 {'ownerUserId': owner, 'email': email, 'createdAt': int(time.time()), 'mfaRequired': False})
    print('\nOwner configured. Password was not saved. App session is in macOS Keychain.')
    print('Next: restart the backend/app. Google sign-in uses this same Owner account; no separate MFA setup is required.')


if __name__ == '__main__':
    try:
        main()
    except (RuntimeError, OSError, ValueError, KeyError, subprocess.TimeoutExpired) as error:
        print('Setup stopped:', str(error), file=sys.stderr)
        sys.exit(1)
