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

tmp="$(mktemp -d)"
trap 'rm -rf -- "$tmp"' EXIT
mkdir "$tmp/snapshot"
docker exec "$postgres" pg_dump --format=custom --no-owner --no-privileges -U samplevault_app -d samplevault > "$tmp/snapshot/catalog.dump"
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
restic backup --tag samplevault-production --stdin --stdin-filename samplevault-catalog.tar < "$tmp/samplevault-catalog.tar"
