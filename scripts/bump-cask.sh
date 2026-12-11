#!/bin/sh
# Points a cask at a release (NORE-498): sets `version` and `sha256`, and the zip's name.
#   scripts/bump-cask.sh <cask.rb> <version> <sha256>
# Used by the release workflow on chauveaul/homebrew-tap, and by hand.
set -eu
cask=$1 version=$2 sha=$3
sed -i.bak \
  -e "s/^  version \".*\"/  version \"$version\"/" \
  -e "s/^  sha256 \".*\"/  sha256 \"$sha\"/" \
  -e 's/_darwin_arm64\.app\.zip/_darwin_universal.app.zip/' \
  "$cask"
rm -f "$cask.bak"
grep -E '^  (version|sha256) ' "$cask"
