#!/usr/bin/env python3
"""Create/clean one disposable active listener for explicitly invoked native live tests.

No email is sent. Existing accounts and the desktop Keychain session are untouched.
The temporary JWT is mode0600 and is consumed only by cfg(test) native code.
"""
import argparse
import importlib.util
import json
from pathlib import Path
import re
import secrets
import uuid
from supabase_service import management, request, save_private, state

ROOT=Path(__file__).resolve().parents[1]
parser=argparse.ArgumentParser(description=__doc__)
parser.add_argument('action',choices=['create','cleanup'])
args=parser.parse_args()
spec=importlib.util.spec_from_file_location('cloud_config',ROOT/'scripts/configure-cloud.py')
config=importlib.util.module_from_spec(spec);spec.loader.exec_module(config)
values=config.read_env();base=values['SUPABASE_URL'];admin={'apikey':values['SUPABASE_SECRET_KEY']}
if admin['apikey'].startswith('eyJ'):admin['Authorization']='Bearer '+admin['apikey']
path=ROOT/'data/cloud/secrets/listen-validation.json'

def query(sql):
    return management('/v1/projects/'+state()['projectRef']+'/database/query','POST',{'query':sql})

if args.action=='create':
    if path.exists() or path.is_symlink():raise SystemExit('Clean up the previous private fixture first.')
    run=uuid.uuid4().hex;email='samplevault-stream-validation-'+run+'@example.invalid';password=secrets.token_urlsafe(32)
    user=request(base+'/auth/v1/admin/users','POST',{'email':email,'password':password,'email_confirm':True,'user_metadata':{'purpose':'samplevault-listen-validation','validation_run':run}},admin)
    identity=str(uuid.UUID(user['id']))
    fixture={'fixture_user':identity,'fixture_email':email,'fixture_run':run}
    save_private(path,fixture) # Retain the identity for cleanup even if sign-in fails.
    tokens=request(base+'/auth/v1/token?grant_type=password','POST',{'email':email,'password':password},{'apikey':values['SUPABASE_PUBLIC_KEY']})
    del password
    assert tokens['user']['id']==identity
    query("INSERT INTO users(id,email,status,created_at) VALUES('"+identity+"','"+email+"','active',0)")
    fixture['access_token']=tokens['access_token'];save_private(path,fixture)
    print('Disposable active listener created without email, wallet or license. Private test session saved.')
else:
    if path.is_symlink():raise SystemExit('Unsafe fixture path.')
    fixture=json.loads(path.read_text());identity=str(uuid.UUID(fixture['fixture_user']));email=fixture['fixture_email'];run=fixture['fixture_run']
    if not re.fullmatch('[0-9a-f]{32}',run) or email!='samplevault-stream-validation-'+run+'@example.invalid':raise SystemExit('Not this validation fixture.')
    user=request(base+'/auth/v1/admin/users/'+identity,headers=admin)
    if user.get('user',user).get('user_metadata',{}).get('validation_run')!=run:raise SystemExit('Fixture ownership check failed.')
    count=query("SELECT (SELECT count(*) FROM orders WHERE user_id='"+identity+"')+(SELECT count(*) FROM licenses WHERE user_id='"+identity+"')+(SELECT count(*) FROM subscriptions WHERE user_id='"+identity+"') AS n")[0]['n']
    if count:raise SystemExit('Unexpected transactional records; cleanup requires review.')
    query("BEGIN; DELETE FROM wallets WHERE user_id='"+identity+"'; DELETE FROM credits_ledger WHERE user_id='"+identity+"'; DELETE FROM users WHERE id='"+identity+"' AND email='"+email+"'; COMMIT;")
    request(base+'/auth/v1/admin/users/'+identity,'DELETE',headers=admin)
    path.unlink();print('Disposable validation listener and private session removed.')
