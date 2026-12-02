#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
profile=${1:-release}
case "$profile" in
  release) cargo build --locked --release ;;
  debug) cargo build --locked ;;
  *) printf '%s\n' 'Usage: scripts/package.sh [release|debug]' >&2; exit 1 ;;
esac
mkdir -p dist/Cove.app/Contents/MacOS dist/Cove.app/Contents/Resources
cp "target/$profile/cove" dist/Cove.app/Contents/MacOS/cove
cp assets/Info.plist dist/Cove.app/Contents/Info.plist
cp assets/cove.svg dist/Cove.app/Contents/Resources/cove.svg
cp assets/Cove.icns dist/Cove.app/Contents/Resources/Cove.icns
codesign --force --sign - dist/Cove.app
printf '%s\n' "Built $(pwd)/dist/Cove.app"
