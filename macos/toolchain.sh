# Shared by the native build and the local checks. Run from the repository root.
if [[ "$(uname -s)" != Darwin ]]; then
    echo "The native editor requires macOS, Swift 6 and the macOS SDK." >&2
    exit 1
fi
export MACOSX_DEPLOYMENT_TARGET=14.0
export CARGO_PROFILE_RELEASE_STRIP=none
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/src-tauri/target/appkit}"
mkdir -p "$CARGO_TARGET_DIR"
cargo_options=(--locked --release --manifest-path src-tauri/Cargo.toml
    --no-default-features --features appkit --lib)
swift_options=(-parse-as-library -swift-version 6 -O -whole-module-optimization
    -target "$(uname -m)-apple-macos$MACOSX_DEPLOYMENT_TARGET"
    -module-cache-path "${SWIFT_MODULE_CACHE:-$CARGO_TARGET_DIR/swift-modules}")

# The application and the optional window checks use identical engine and view
# sources. Only their program entry points differ.
link_editor() {
    local entry="$1" destination="$2"
    shift 2
    xcrun swiftc "${swift_options[@]}" -import-objc-header macos/Extents.h \
        "$entry" "$@" macos/Sources/*.swift "$CARGO_TARGET_DIR/release/libextents_lib.a" \
        -framework AppKit -framework Metal -framework CoreGraphics -framework QuartzCore \
        -framework CoreFoundation -framework IOKit -framework Security -framework SystemConfiguration \
        -lz -lc++ -Xlinker -dead_strip -o "$destination"
}
