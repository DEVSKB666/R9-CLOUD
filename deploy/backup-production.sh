#!/usr/bin/env bash
set -euo pipefail
umask 077

project=${SAMPLEVAULT_BACKUP_ROOT:-/home/ubuntu/samplevault/owner-pilot}
postgres=${SAMPLEVAULT_BACKUP_POSTGRES:-samplevault-owner-postgres-1}
case "${RESTIC_REPOSITORY:-}" in
  s3:*|sftp:*|rest:https://*) ;;
  *) echo "Configure a private off-VPS Restic repository" >&2; exit 1 ;;
esac
command -v restic >/dev/null

started_ms=$(( $(date +%s) * 1000 ))
snapshot_id=""
size_bytes=0
stage="dump"

# Report the run to Admin Web (backup_runs, migration 019). Reporting never
# changes the backup's own exit status, and fails quietly before migration 019.
report() {
  local status=$?
  local ok=0 error=""
  if [ "$status" -eq 0 ]; then ok=1; else error="Backup failed during ${stage} (exit ${status})"; fi
  docker exec -i "$postgres" psql -q -v ON_ERROR_STOP=1 -U samplevault_app -d samplevault \
    -v id="$(cat /proc/sys/kernel/random/uuid 2>/dev/null || uuidgen)" \
    -v started="$started_ms" -v finished="$(( $(date +%s) * 1000 ))" -v ok="$ok" \
    -v size="$size_bytes" -v snapshot="$snapshot_id" -v error="$error" -v host="$(hostname -s)" \
    >/dev/null 2>&1 <<'SQL' || echo "Backup result not recorded in backup_runs" >&2
INSERT INTO backup_runs(id,started_at,finished_at,ok,size_bytes,snapshot_id,error,host)
VALUES (:'id', :started, :finished, :ok, :size, :'snapshot', :'error', :'host');
SQL
  rm -rf -- "$tmp"
  exit "$status"
}

tmp="$(mktemp -d)"
trap report EXIT
mkdir "$tmp/snapshot"
docker exec "$postgres" pg_dump --format=custom --no-owner --no-privileges -U samplevault_app -d samplevault > "$tmp/snapshot/catalog.dump"
stage="source index"
python3 - "$project/state/cloud/catalog/library.sqlite" "$tmp/snapshot/source-index.sqlite" <<'PY'
from pathlib import Path
import sqlite3, sys
source = Path(sys.argv[1]).resolve()
with sqlite3.connect(source.as_uri() + "?mode=ro", uri=True, timeout=20) as original:
    with sqlite3.connect(sys.argv[2]) as snapshot:
        original.backup(snapshot)
        if snapshot.execute("pragma quick_check").fetchone() != ("ok",):
            raise SystemExit("Source index backup failed verification")
PY
# These files contain the sealed offline credential and its key. Restic encrypts
# the archive before transfer. The temporary archive remains root-readable only.
stage="archive"
mkdir "$tmp/snapshot/secrets"
for name in drive.key drive.token drive.disabled drive.rejected; do
  path="$project/state/cloud/secrets/$name"
  if [ -f "$path" ] && [ ! -L "$path" ]; then
    install -m 0600 "$path" "$tmp/snapshot/secrets/$name"
  fi
done
(
  cd "$tmp/snapshot"
  shopt -s nullglob
  sha256sum catalog.dump source-index.sqlite secrets/* > SHA256SUMS
  tar -cf "$tmp/samplevault-catalog.tar" catalog.dump source-index.sqlite secrets SHA256SUMS
)
size_bytes=$(stat -c %s "$tmp/samplevault-catalog.tar" 2>/dev/null || stat -f %z "$tmp/samplevault-catalog.tar")
stage="upload"
restic backup --json --tag samplevault-production --stdin --stdin-filename samplevault-catalog.tar \
  < "$tmp/samplevault-catalog.tar" > "$tmp/restic.json"
snapshot_id=$(python3 -c 'import json,sys
for line in open(sys.argv[1]):
    try: v=json.loads(line)
    except ValueError: continue
    if v.get("message_type")=="summary": print(v.get("snapshot_id","")[:64])' "$tmp/restic.json")
