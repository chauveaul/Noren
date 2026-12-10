#!/bin/sh
# Builds target/NorenWifiProbe.app (ad-hoc signed LSUIElement agent with a location usage string).
set -e
cd "$(dirname "$0")/../../.."
APP=target/NorenWifiProbe.app
rm -rf "$APP"; mkdir -p "$APP/Contents/MacOS"
swiftc -O -o "$APP/Contents/MacOS/NorenWifiProbe" spikes/tools/wifi-location/main.swift
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>dev.noren.spike.wifi-probe</string>
  <key>CFBundleName</key><string>NorenWifiProbe</string>
  <key>CFBundleExecutable</key><string>NorenWifiProbe</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.0.0</string>
  <key>LSUIElement</key><true/>
  <key>NSLocationUsageDescription</key><string>noren shows your Wi-Fi network name, which macOS treats as location data.</string>
  <key>NSLocationWhenInUseUsageDescription</key><string>noren shows your Wi-Fi network name, which macOS treats as location data.</string>
  <key>NSLocationAlwaysAndWhenInUseUsageDescription</key><string>noren shows your Wi-Fi network name, which macOS treats as location data.</string>
</dict></plist>
PLIST
codesign --force --sign - "$APP"
echo "$APP"
