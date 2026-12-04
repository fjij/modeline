#!/bin/sh
# Builds the site GitHub Pages serves, into target/pages: the kanban app, the review app and a front page.
# BASE is the path the site is served under. Uses a cargo target dir of its own, like the browser tests.
set -e
cd "$(dirname "$0")/.."
BASE="${BASE:-/modeline}"
export CARGO_TARGET_DIR="$PWD/target/pages-build"
rm -rf target/pages
for app in kanban review; do
  (cd "apps/$app" && nix develop ../.. --command trunk build --release --public-url "$BASE/$app/" --dist "../../target/pages/$app")
  cp "apps/$app/mark.svg" "target/pages/$app/"
done
cp pages/index.html pages/icon.svg pages/mark.svg target/pages/
