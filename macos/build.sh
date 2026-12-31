#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
source macos/toolchain.sh

out="${1:-$CARGO_TARGET_DIR/release/Extents AppKit.app}"
check_destination() {
    if [[ "$out" != *.app || -L "$out" ]]; then
        echo "Choose a local .app output path." >&2
        exit 1
    fi
    if [[ ! -e "$out" ]]; then return; fi
    local existing
    existing="$(plutil -extract CFBundleIdentifier raw "$out/Contents/Info.plist" 2>/dev/null || true)"
    if [[ "$existing" != "local.extents.review.appkit" ]]; then
        echo "Refusing to replace a different application. Choose a new .app path." >&2
        exit 1
    fi
}
check_destination

cargo build "${cargo_options[@]}"
mkdir -p "$(dirname "$out")"
stage="$(mktemp -d "$(dirname "$out")/.extents-build.XXXXXXXX")"
cleanup() {
    # Keep the last build recoverable if installation is interrupted.
    if [[ -d "$stage/previous.app" && ! -e "$out" && ! -L "$out" ]]; then
        mv "$stage/previous.app" "$out" || {
            echo "Previous app kept at $stage/previous.app" >&2
            return 1
        }
    fi
    rm -rf "$stage"
}
trap cleanup EXIT
bundle="$stage/Extents AppKit.app"
mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources/legal"
cp macos/Info.plist "$bundle/Contents/"
cp src-tauri/icons/icon.icns "$bundle/Contents/Resources/Extents.icns"
cp LICENSE legal/{THIRD_PARTY_NOTICES.md,LICENSING.md,LGPL-2.1.txt,RELINKING.md} "$bundle/Contents/Resources/legal/"
link_editor macos/Main.swift "$bundle/Contents/MacOS/ExtentsAppKit"
plutil -lint "$bundle/Contents/Info.plist"
codesign --force --sign - "$bundle"
codesign --verify --strict "$bundle"

# Replace only an earlier review build, and only after the new one is valid.
check_destination
if [[ -e "$out" ]]; then mv "$out" "$stage/previous.app"; fi
mv "$bundle" "$out"
printf 'Built %s\n' "$out"
