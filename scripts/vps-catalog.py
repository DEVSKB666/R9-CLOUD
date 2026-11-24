#!/usr/bin/env python3
"""Move SampleVault catalog rows and Google identity links through a private directory."""
import argparse
import json
import os
import re
import subprocess
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]


def tables():
    migrations = ROOT / "crates/server/migrations"
    return sorted({
        name for path in migrations.glob("*.sql")
        for name in re.findall(r"CREATE TABLE IF NOT EXISTS ([a-z_][a-z_0-9]*)", path.read_text())
        if name not in {"google_identities", "login_flows", "login_tickets", "login_sessions"}
    })


def psql(sql, *args):
    return subprocess.run(
        ["psql", "-X", "-qAt", "-v", "ON_ERROR_STOP=1", *args],
        input=sql, text=True, stdout=subprocess.PIPE, check=True,
    ).stdout


def counts(names):
    return {name: int(count) for row in psql(
        " UNION ALL ".join(f"SELECT '{name}', count(*) FROM public.{name}" for name in names) + ";"
    ).splitlines() for name, count in [row.split("|")]}


def binary_major(binary):
    version = subprocess.check_output([binary, "--version"], text=True)
    return int(re.search(r"\(PostgreSQL\) (\d+)", version)[1])


def export(directory):
    # A fresh directory prevents overwriting a known-good export.
    directory.mkdir(mode=0o700)
    names = tables()
    (directory / "export-version.json").write_text(json.dumps({
        "postgres": int(psql("SHOW server_version_num;")) // 10000,
        "pgDump": binary_major("pg_dump"),
    }) + "\n")
    snapshot = subprocess.Popen(
        ["psql", "-X", "-qAt", "-v", "ON_ERROR_STOP=1"],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
    )
    try:
        snapshot.stdin.write("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY; SELECT pg_export_snapshot();\n")
        snapshot.stdin.flush()
        token = snapshot.stdout.readline().strip()
        if not re.fullmatch(r"[0-9A-Fa-f-]+", token):
            raise RuntimeError("Could not open a consistent catalog snapshot.")
        subprocess.run([
            "pg_dump", "--format=custom", "--no-acl", "--no-owner", "--snapshot", token,
            "--file", str(directory / "catalog.dump"),
            *[f"--table=public.{name}" for name in names],
        ], check=True)
        connection = f"BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY; SET TRANSACTION SNAPSHOT '{token}';"
        rows = psql(connection + """
            COPY (
                SELECT i.identity_data->>'sub', u.id
                FROM auth.identities i JOIN public.users u ON u.id=i.user_id::text
                WHERE i.provider='google' AND coalesce(i.identity_data->>'sub','') <> ''
                ORDER BY u.id
            ) TO STDOUT WITH (FORMAT csv);
            COMMIT;
        """)
        (directory / "google-identities.csv").write_text(rows)
        results = psql(connection + " UNION ALL ".join(
            f"SELECT '{name}',count(*) FROM public.{name}" for name in names
        ) + "; COMMIT;")
        stats = dict(row.split("|") for row in results.splitlines())
        (directory / "catalog-counts.json").write_text(json.dumps(stats, indent=2) + "\n")
    finally:
        snapshot.stdin.close()
        snapshot.wait(timeout=10)


def restore(directory):
    stats = json.loads((directory / "catalog-counts.json").read_text())
    if set(stats) != set(tables()):
        raise RuntimeError("Catalog export schema differs from this release.")
    versions = json.loads((directory / "export-version.json").read_text())
    destination_major = int(psql("SHOW server_version_num;")) // 10000
    if destination_major < max(versions["postgres"], versions["pgDump"], binary_major("pg_restore")):
        raise RuntimeError("Use PostgreSQL at least as recent as the source and migration clients.")
    target = psql("SELECT current_database();").strip()
    safe_name = target == "samplevault" or target.startswith("samplevault_stage")
    if not safe_name or psql("SELECT to_regclass('public.users') IS NULL;").strip() != "t":
        raise RuntimeError("Restore requires a fresh SampleVault database.")
    subprocess.run([
        "pg_restore", "--single-transaction", "--exit-on-error", "--no-owner",
        "--no-privileges", "--dbname", target, str(directory / "catalog.dump"),
    ], check=True)
    actual = counts(stats)
    if actual != {name: int(count) for name, count in stats.items()}:
        raise RuntimeError("Restored catalog counts differ from the backup.")
    # The app migration subsequently creates sessions and views. No auth password
    # hashes or Supabase service tables are restored.
    psql("""BEGIN;
    CREATE TABLE IF NOT EXISTS public.google_identities (
        google_sub TEXT PRIMARY KEY,
        user_id TEXT NOT NULL UNIQUE REFERENCES public.users(id)
    );
    COMMIT;""")
    mapping = (directory / "google-identities.csv").read_text()
    if mapping:
        psql("COPY public.google_identities(google_sub,user_id) FROM STDIN WITH (FORMAT csv);\n"
             + mapping + "\\.\n")
    print(f"Verified {len(actual)} tables, {actual['samples']} samples, {actual['users']} users.")


def main():
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("export", "restore"))
    parser.add_argument("directory", type=Path)
    args = parser.parse_args()
    (export if args.action == "export" else restore)(args.directory)


if __name__ == "__main__":
    main()
