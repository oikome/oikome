#!/bin/sh
# Copyright 2025 The Oikome Authors
# SPDX-License-Identifier: Apache-2.0
#
# Build the Rust core for the platform Xcode is building, as Xcode's
# "Build Rust core" phase or by hand: build-core.sh <iphonesimulator|iphoneos> <Debug|Release>.
set -eu

platform=${1:-${PLATFORM_NAME:-iphonesimulator}}
configuration=${2:-${CONFIGURATION:-Debug}}
case "$platform" in
    iphonesimulator) target=aarch64-apple-ios-sim ;;
    iphoneos) target=aarch64-apple-ios ;;
    *) echo "build-core.sh: no Rust target for $platform" >&2; exit 1 ;;
esac
case "$configuration" in
    Release) profile=release; flag=--release ;;
    *) profile=debug; flag= ;;
esac

root=$(cd "$(dirname "$0")/../../.." && pwd)
# Xcode runs build phases with its own PATH; cargo is where rustup puts it.
PATH="$HOME/.cargo/bin:$PATH"
target_dir=${CARGO_TARGET_DIR:-$root/target}
# Xcode's environment carries settings for the app's SDK that would point
# cargo's host build scripts at it.
unset SDKROOT IPHONEOS_DEPLOYMENT_TARGET
export IPHONEOS_DEPLOYMENT_TARGET=18.0

cd "$root"
# Only the core builds for iOS (the node's engines do not), so this is the one
# place a package is named rather than the workspace (AGENTS.md §6.2.1).
cargo build -p oikome-ios --lib --target "$target" $flag --target-dir "$target_dir"
out=${BUILT_PRODUCTS_DIR:-$target_dir/ios}
mkdir -p "$out"
cp "$target_dir/$target/$profile/liboikome_ios.a" "$out/liboikome_ios.a"
