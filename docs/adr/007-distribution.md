# ADR-007: Distribution: signed .app, Homebrew cask

- **Status:** Accepted
- **Date:** 2026-12-10
- **Tasks:** NORE-8

## Context

noren needs TCC permissions (Accessibility for the tray and hide-mode, Screen Recording for tray
icons, optionally Location for SSID and Bluetooth). macOS ties these grants to a code signature
and bundle id. A bare binary run from a shell inherits the terminal's grants, which works for
developers and confuses everyone else.

## Decision

- **Bundle:** `Noren.app`, bundle id `io.github.chauveaul.noren`, `LSUIElement = YES` (no Dock icon,
  no app menu), with usage strings for every TCC service we touch. The CLI is
  `Noren.app/Contents/MacOS/noren`, and the cask symlinks it to `noren` on `PATH`, so `noren msg`
  and `noren -c` work as in waybar.
- **Architectures:** universal (`aarch64` + `x86_64`) via `lipo`. Intel costs one extra CI
  target, and the temperature backend differs (SMC vs IOHID, sensors.md).
- **Signing:** Developer ID Application + hardened runtime + notarization (`notarytool`),
  stapled. CI signs only on tags, with secrets in GitHub Actions. Unsigned local builds use an
  ad-hoc signature (`codesign -s -`), whose TCC grants reset on every rebuild (documented in
  CONTRIBUTING).
- **Homebrew:** a cask in `chauveaul/homebrew-tap` (`brew install --cask chauveaul/tap/noren`),
  updated by the release workflow. Later, a formula building from source for people who
  prefer it (no TCC-stable signature, documented).
- **Login item:** `SMAppService.mainApp.register()` behind `noren --install-login-item`; also a
  launchd plist example for nix-darwin users.
- **Updates:** via Homebrew only. No Sparkle, so no network access from the bar itself.
- **Minimum macOS:** 13 (Ventura). `SMAppService` and ScreenCaptureKit's window capture APIs need
  it. Notch geometry APIs need 12.

## Alternatives considered

- **Mac App Store.** The sandbox forbids Accessibility on other apps, private frameworks and
  arbitrary `exec`.
- **Binary only (cargo install).** TCC grants don't stick; fine as a developer path only.

## waybar behaviors we can't match

waybar is started by the compositor (`exec waybar`). On macOS, noren starts as a login item, or
from makiwm's config `spawn-at-startup "noren"`.

## Consequences

Releases need an Apple Developer account and CI secrets (`APPLE_ID`, team id, an app-specific
password or API key, and the certificate p12). Until they exist, releases are ad-hoc signed and
say so.
