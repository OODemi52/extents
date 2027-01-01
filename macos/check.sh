#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
source macos/toolchain.sh

window_sources=(macos/Tests/WindowChecks.swift macos/Tests/DiagnosticsProbe.swift)

run_window() (
    scratch="$(mktemp -d "${TMPDIR:-/tmp}/extents-window.XXXXXXXX")"
    trap 'rm -rf "$scratch"' EXIT
    HOME="$scratch" CFFIXED_USER_HOME="$scratch" TMPDIR="$scratch/" \
        "$CARGO_TARGET_DIR/WindowChecks" "$scratch" "$@"
)

case "${1:-}" in
    "")
        # Catch SDK and Swift compatibility errors before compiling the engine.
        xcrun swiftc "${swift_options[@]}" -typecheck -import-objc-header macos/Extents.h \
            macos/Main.swift macos/Sources/*.swift
        xcrun swiftc "${swift_options[@]}" -typecheck -import-objc-header macos/Extents.h \
            "${window_sources[@]}" macos/Sources/*.swift
        xcrun swiftc "${swift_options[@]}" -import-objc-header macos/Extents.h \
            macos/Sources/{LibraryWrites,Messages,Editing,Model,Placement,ScopeImage,ColorCube,LocalDiagnostics}.swift \
            macos/Tests/EditorChecks.swift -o "$CARGO_TARGET_DIR/EditorChecks"
        EXTENTS_LOCAL_DIAGNOSTICS=1 "$CARGO_TARGET_DIR/EditorChecks"
        cargo test "${cargo_options[@]}"
        ;;
    --gpu)
        cargo test "${cargo_options[@]}" -- --ignored --test-threads=1
        ;;
    --window|--diagnostics)
        cargo build "${cargo_options[@]}"
        link_editor "${window_sources[0]}" "$CARGO_TARGET_DIR/WindowChecks" "${window_sources[1]}"
        if [[ "$1" == --diagnostics ]]; then
            for enabled in 0 1 1 0; do
                EXTENTS_LOCAL_DIAGNOSTICS="$enabled" run_window --diagnostics
            done
        else
            run_window
        fi
        ;;
    *) echo "Usage: bash macos/check.sh [--gpu | --window | --diagnostics]" >&2; exit 2 ;;
esac
