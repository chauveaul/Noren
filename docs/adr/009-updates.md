# ADR-009: Updates through package managers, with an explicit update check

- **Status:** Accepted
- **Date:** 2026-12-11
- **Tasks:** NORE-501

## Context

A status bar runs all day and is installed by people who live in a terminal. The usual Mac
options for updates are Sparkle (an updater framework inside the app) or none at all.

- Sparkle replaces the app in place. That fights Homebrew, which then thinks a stale version
  is installed, and nix, whose store is read-only. It also adds a framework, an appcast feed and
  an EdDSA key to manage.
- noren's privacy promise is that it calls no servers (docs/security.md). A background check
  would be the one exception, on by default.

## Decision

- **Package managers deliver updates.** Homebrew (`brew upgrade --cask noren`, or the
  `noren@beta` cask for release candidates) and the nix flake. The release workflow opens the
  tap pull request (NORE-498) and updates the flake (`scripts/bump-flake.sh`).
- **No background checks, no Sparkle.** noren never contacts a server on its own.
- **`noren check-update`** asks GitHub's releases API when *you* run it, compares versions
  (release candidates count only if you're on one), and prints how to upgrade for the way
  noren was installed. `noren doctor` points to it.
- **Permissions survive updates** because releases are signed with a stable designated
  requirement: the local signing certificate today (the cask re-signs on install), Developer ID
  once notarization is set up (ADR-007, NORE-493).

## Consequences

- People who don't use a package manager update by downloading the DMG; the release notes and
  `noren check-update` tell them a new version exists.
- If we ever want in-app updates, it's a new ADR, and Sparkle would be opt-in.
