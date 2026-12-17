#!/bin/sh
# Check normal dependencies separately. A workspace build unifies both feature sets.
set -eu
cd "$(dirname "$0")/.."

check_tree() {
    label=$1
    forbidden=$2
    required=$3
    shift 3
    tree=$(cargo tree --locked --prefix none --edges normal "$@")
    if printf '%s\n' "$tree" | grep -E "^($forbidden) "; then
        echo "$label contains an unexpected rendering dependency" >&2
        exit 1
    fi
    for package in $required; do
        if ! printf '%s\n' "$tree" | grep "^$package " >/dev/null; then
            echo "$label is missing $package" >&2
            exit 1
        fi
    done
    echo "$label dependencies OK"
}

native='surface|surface-app|surface-material|surface-platform|surface-wgpu|taffy|wgpu|winit'
html='weave-view weave-surface surface-material-html'
check_tree "SSR" "$native" "$html" -p surface-showcase
check_tree "Hydration" "$native" "$html" -p surface-showcase --target wasm32-unknown-unknown \
    --no-default-features --features hydrate
dom='surface-material-html|weave-view|weave'
check_tree "Desktop controls" "$dom|surface-platform|surface-wgpu|wgpu|winit" \
    'weave-desktop surface-material' \
    -p weave-surface --no-default-features --features desktop
check_tree "Desktop runtime" "$dom|surface-material|surface-platform|surface-wgpu|wgpu|winit" \
    'weave-reactive surface surface-app' -p weave-desktop
# Cargo can inspect the macOS graph on a Linux runner without linking the app.
check_tree "macOS example" "$dom" 'weave-desktop surface-platform surface-wgpu wgpu' \
    -p desktop --target aarch64-apple-darwin
