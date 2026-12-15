#!/usr/bin/env bash
# Publishes the framework crates to crates.io, with the demo template copied into websnob_cli so an installed `websnob new` has it.
# Usage: ./publish-crates.sh [--dry-run]
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
TEMPLATE="$ROOT/websnob_cli/template"

DRY_RUN=""
case "${1:-}" in
  --dry-run) DRY_RUN="--dry-run" ;;
  "") ;;
  *) echo "unknown argument: $1" >&2; exit 1 ;;
esac

cd "$ROOT"
if [[ -n "$(git status --porcelain)" ]]; then
  echo "error: commit or stash your changes first, only committed files are published" >&2
  exit 1
fi
if [[ -e "$TEMPLATE" ]]; then
  echo "error: $TEMPLATE already exists, remove it first" >&2
  exit 1
fi

echo "==> Copying the committed demo and demo_models into $TEMPLATE"
trap 'rm -rf "$TEMPLATE"' EXIT
mkdir -p "$TEMPLATE"
git archive HEAD demo demo_models | tar -x -C "$TEMPLATE"
# Cargo leaves any folder with a Cargo.toml out of a package; websnob_cli's build.rs renames them back.
find "$TEMPLATE" -name Cargo.toml -execdir mv Cargo.toml Cargo.toml.template \;

echo "==> Publishing${DRY_RUN:+ (dry run)}"
# --allow-dirty is for the template copy only: the check above made sure nothing else is uncommitted.
cargo publish --workspace --exclude demo --exclude demo_models --allow-dirty $DRY_RUN
