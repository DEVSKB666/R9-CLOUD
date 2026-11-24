#!/bin/sh
set -eu
export SAMPLEVAULT_APP_PASSWORD="$(cat /run/secrets/postgres_app)"
psql -X --username "$POSTGRES_USER" --dbname "$POSTGRES_DB" -v ON_ERROR_STOP=1 <<'SQL'
\getenv app_password SAMPLEVAULT_APP_PASSWORD
CREATE ROLE samplevault_app LOGIN PASSWORD :'app_password' NOSUPERUSER NOCREATEROLE NOCREATEDB;
REVOKE ALL ON DATABASE samplevault FROM PUBLIC;
GRANT CONNECT, TEMPORARY ON DATABASE samplevault TO samplevault_app;
REVOKE ALL ON SCHEMA public FROM PUBLIC;
ALTER SCHEMA public OWNER TO samplevault_app;
SQL
unset SAMPLEVAULT_APP_PASSWORD
