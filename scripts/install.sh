#!/bin/sh
# Copyright 2025 The Oikome Authors
# SPDX-License-Identifier: Apache-2.0

set -eu

if [ "$(uname -s)" != "Darwin" ] || [ "$(uname -m)" != "arm64" ]; then
  echo "Oikome currently supports Apple-silicon Macs only." >&2
  exit 1
fi

version=${OIKOME_VERSION:-latest}
base=${OIKOME_RELEASE_BASE:-https://github.com/oikome/oikome/releases}
if [ "$version" = "latest" ]; then
  url="$base/latest/download"
else
  tag=$version
  case "$tag" in
    v*) ;;
    *) tag="v$tag" ;;
  esac
  url="$base/download/$tag"
fi
asset=Oikome-aarch64-apple-darwin.zip
temporary=$(mktemp -d "${TMPDIR:-/tmp}/oikome-install.XXXXXX")
trap 'rm -rf "$temporary"' EXIT HUP INT TERM

curl --fail --location --silent --show-error "$url/$asset" --output "$temporary/$asset"
curl --fail --location --silent --show-error "$url/$asset.sha256" --output "$temporary/$asset.sha256"
(
  cd "$temporary"
  shasum -a 256 -c "$asset.sha256"
)
ditto -x -k "$temporary/$asset" "$temporary/unpacked"
test -d "$temporary/unpacked/Oikome.app"

if [ -n "${OIKOME_INSTALL_DIR:-}" ]; then
  applications=$OIKOME_INSTALL_DIR
elif [ -w /Applications ]; then
  applications=/Applications
else
  applications=$HOME/Applications
fi
mkdir -p "$applications"
if [ -e "$applications/Oikome.app" ]; then
  mv "$applications/Oikome.app" "$temporary/Oikome.previous.app"
fi
if ! ditto "$temporary/unpacked/Oikome.app" "$applications/Oikome.app"; then
  if [ -d "$temporary/Oikome.previous.app" ]; then
    mv "$temporary/Oikome.previous.app" "$applications/Oikome.app"
  fi
  exit 1
fi
printf 'Oikome is installed in %s. Your data stays in %s/Oikome when you uninstall the app.\n' \
  "$applications/Oikome.app" "$HOME"
