#!/bin/sh
# Builds the apps for the browser tests, into target/test: a cargo target dir of their own, so a dev server
# building into the usual one is left alone.
set -e
cd "$(dirname "$0")/../.."
export CARGO_TARGET_DIR="$PWD/target/test"
for app in jira review kanban; do
  (cd "apps/$app" && nix develop ../.. --command trunk build --release --dist "$CARGO_TARGET_DIR/dist-$app")
done
