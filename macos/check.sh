#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
source macos/toolchain.sh

case "${1:-}" in
    "")
        # Catch SDK and Swift compatibility errors before compiling the engine.
        for entry in macos/Main.swift macos/Tests/WindowChecks.swift; do
            xcrun swiftc "${swift_options[@]}" -typecheck -import-objc-header macos/Extents.h \
                "$entry" macos/Sources/*.swift
        done
        xcrun swiftc "${swift_options[@]}" \
            macos/Sources/{LibraryWrites,Messages,Editing,Model,Placement,ScopeImage,ColorCube}.swift \
            macos/Tests/EditorChecks.swift -o "$CARGO_TARGET_DIR/EditorChecks"
        "$CARGO_TARGET_DIR/EditorChecks"
        cargo test "${cargo_options[@]}"
        ;;
    --gpu)
        cargo test "${cargo_options[@]}" -- --ignored --test-threads=1
        ;;
    --window)
        cargo build "${cargo_options[@]}"
        link_editor macos/Tests/WindowChecks.swift "$CARGO_TARGET_DIR/WindowChecks"
        scratch="$(mktemp -d "${TMPDIR:-/tmp}/extents-window.XXXXXXXX")"
        trap 'rm -rf "$scratch"' EXIT
        HOME="$scratch" CFFIXED_USER_HOME="$scratch" TMPDIR="$scratch/" \
            "$CARGO_TARGET_DIR/WindowChecks" "$scratch"
        ;;
    *) echo "Usage: bash macos/check.sh [--gpu | --window]" >&2; exit 2 ;;
esac
