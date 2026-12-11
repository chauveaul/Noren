#!/bin/sh
# Points flake.nix at a release zip (NORE-500): `version` and its SRI `hash`.
#   scripts/bump-flake.sh <version> <path-to-zip>
set -eu
version=$1 zip=$2
sri="sha256-$(shasum -a 256 "$zip" | cut -d' ' -f1 | xxd -r -p | base64)"
cd "$(dirname "$0")/.."
sed -i.bak -e "s|^      version = \".*\";|      version = \"$version\";|" \
  -e "s|^      hash = \".*\";|      hash = \"$sri\";|" flake.nix
rm -f flake.nix.bak
grep -nE '^      (version|hash) = ' flake.nix
