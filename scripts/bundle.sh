#!/bin/sh
# Builds target/Noren.app (ADR-007) through `cargo xtask bundle` (xtask/src/main.rs): the
# release binary in an LSUIElement bundle with packaging/Info.plist, the app icon, and the
# "Noren Local Signing" signature when the keychain has it (scripts/signing-cert.sh), so the
# permissions you grant survive rebuilds.
#
#   scripts/bundle.sh             # build target/Noren.app
#   scripts/bundle.sh --install   # …and copy it to ~/Applications/Noren.app
#   NOREN_HARDENED=1 scripts/bundle.sh   # with the hardened runtime and entitlements
set -e
cd "$(dirname "$0")/.."
exec cargo xtask bundle "$@"
