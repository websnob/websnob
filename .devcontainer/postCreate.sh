#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."

echo "==> Starting PostgreSQL"
sudo service postgresql start

PG_CONF="/etc/postgresql/16/main/postgresql.conf"
PG_HBA="/etc/postgresql/16/main/pg_hba.conf"

echo "==> Allowing a unix socket in /tmp (websnob's test DB connects via socket, not TCP)"
sudo sed -i "s|^#\?unix_socket_directories.*|unix_socket_directories = '/var/run/postgresql, /tmp'|" "$PG_CONF"

echo "==> Trusting local TCP connections (DATABASE_URL has no password, this is a throwaway dev container)"
sudo sed -i "s|^host\s\+all\s\+all\s\+127.0.0.1/32.*|host    all             all             127.0.0.1/32            trust|" "$PG_HBA"

sudo service postgresql restart

echo "==> Creating a superuser role matching the container user ($(whoami))"
if sudo -u postgres psql -tAc "SELECT 1 FROM pg_roles WHERE rolname = '$(whoami)'" | grep -q 1; then
  echo "  (role already exists)"
else
  sudo -u postgres createuser --superuser "$(whoami)"
fi

echo "==> Building secrets tool"
cargo build --quiet -p websnob_cli

echo "==> Creating the demo's settings, unless it has them"
target/debug/websnob --project demo secrets init

echo "==> Checking MASTER_KEY"
if ! target/debug/websnob secrets decrypt > /dev/null; then
  echo "  The app's secrets can't be decrypted. Either:"
  echo "    - Set the MASTER_KEY Codespaces secret, or"
  echo "    - Put the app's MASTER_KEY file in its folder or the repo root"
  exit 1
fi

echo "==> Migrating the dev database"
target/debug/websnob secrets exec dev -- dbmate up

echo "==> Done. 'cargo test' creates and migrates the test database automatically."
