#!/bin/sh
# Builds target/Noren.app (ADR-007): the release binary in an LSUIElement bundle with the TCC
# usage strings. macOS ties permissions (Location for the Wi-Fi name, Accessibility and Screen
# Recording for the tray) to the bundle id and signature. It signs with the "Noren Local
# Signing" certificate when the keychain has it (scripts/signing-cert.sh makes one), so grants
# survive rebuilds; otherwise ad-hoc, whose signature changes with every build and resets them.
#
#   scripts/bundle.sh             # build target/Noren.app
#   scripts/bundle.sh --install   # …and copy it to ~/Applications/Noren.app
set -e
cd "$(dirname "$0")/.."

cargo build --release -p noren
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
APP=target/Noren.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS"
cp target/release/noren "$APP/Contents/MacOS/noren"

USAGE_LOCATION="noren shows your Wi-Fi network name, which macOS treats as location data. It never reads your position."
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>io.github.chauveaul.noren</string>
  <key>CFBundleName</key><string>Noren</string>
  <key>CFBundleDisplayName</key><string>Noren</string>
  <key>CFBundleExecutable</key><string>noren</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleVersion</key><string>${VERSION}</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>LSUIElement</key><true/>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSLocationUsageDescription</key><string>${USAGE_LOCATION}</string>
  <key>NSLocationWhenInUseUsageDescription</key><string>${USAGE_LOCATION}</string>
  <key>NSLocationAlwaysAndWhenInUseUsageDescription</key><string>${USAGE_LOCATION}</string>
  <key>NSAudioCaptureUsageDescription</key><string>noren's cava module draws a spectrum of the audio your Mac is playing. Nothing is recorded or saved.</string>
  <key>NSBluetoothAlwaysUsageDescription</key><string>noren shows Bluetooth status and connected devices' batteries in the bar (the bluetooth and upower modules).</string>
  <key>NSAppleEventsUsageDescription</key><string>Your bar's scripts (custom modules, on-click commands) can ask other apps for information, such as the song Music is playing.</string>
</dict></plist>
PLIST

IDENTITY="Noren Local Signing"
# NOREN_HARDENED=1: the hardened runtime with packaging/noren.entitlements, as a notarized
# release needs (NORE-484). Off by default for local builds.
HARDENED=""
if [ "${NOREN_HARDENED:-}" = 1 ]; then
  HARDENED="--options runtime --entitlements packaging/noren.entitlements"
fi
if security find-certificate -c "$IDENTITY" >/dev/null 2>&1; then
  # Its designated requirement (bundle id + this certificate) stays the same across builds.
  # shellcheck disable=SC2086
  codesign --force $HARDENED --sign "$IDENTITY" "$APP"
  SIGNED="signed with $IDENTITY"
else
  # shellcheck disable=SC2086
  codesign --force $HARDENED --sign - "$APP"
  SIGNED="ad-hoc signed; scripts/signing-cert.sh keeps permissions across rebuilds"
fi
echo "built $APP ($VERSION, $SIGNED)"

if [ "$1" = "--install" ]; then
  mkdir -p "$HOME/Applications"
  rm -rf "$HOME/Applications/Noren.app"
  cp -R "$APP" "$HOME/Applications/Noren.app"
  echo "installed $HOME/Applications/Noren.app (start it with: open -a Noren)"
fi
