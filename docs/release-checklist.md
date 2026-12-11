# Release checklist (NORE-531)

For every release; a release candidate stops at "Publish". Copy it into the release's
tracking task and tick it off.

## Freeze

- [ ] Every task of the milestone is done or moved, with a comment saying why.
- [ ] No open `bug` issue labelled `release-blocker`.
- [ ] `docs/known-limits.md` lists what's still missing, and `docs/roadmap.md` what's next.

## Gates

- [ ] CI is green on `main`: macOS 14, 15 and 26, clippy, MSRV, coverage, corpus, machete,
      deny, audit, commit keys, generated docs.
- [ ] `cargo test --release -p noren-core --test perf -- --ignored` (performance budgets).
- [ ] `cargo test -p noren --test golden -- --ignored` (golden images).
- [ ] `python3 scripts/gen-docs.py --check` and `mdbook build` (no warnings).
- [ ] `scripts/fetch-corpus.sh && python3 scripts/corpus-report.py`: no config or style errors.
- [ ] The manual edge cases that changed (docs/testing/edge-cases.md): sleep/wake, display
      hot-plug, fullscreen, the notch, light/dark.

## Dogfood

- [ ] A day on the candidate with a real config (`cargo xtask bundle --install`).
- [ ] `noren doctor` is clean; `scripts/perf.sh` within budget; no crash report.
- [ ] A Linux config through `noren migrate` runs with no `isn't available` warnings left.

## Version

- [ ] `version` in `Cargo.toml` (`1.2.3`, or `1.2.3-rc.N`); `cargo update -w`.
- [ ] `git cliff --tag v<version> -o CHANGELOG.md` and read it.
- [ ] Commit `NORE-<key>: release <version>`.

## Publish

- [ ] `git tag v<version> && git push origin main v<version>`.
- [ ] The Release workflow is green: universal zip and DMG attached, notes from the changelog,
      a pre-release for `-rc` tags.
- [ ] Without the Apple secrets, the DMG isn't notarized: say so in the notes.
- [ ] The tap: the workflow's PR (or `scripts/bump-cask.sh` by hand) for `noren` or
      `noren@beta`; `brew audit --cask --online chauveaul/tap/<cask>`; install it on a clean
      user and check the permissions survive an upgrade.
- [ ] `scripts/bump-flake.sh <version> <zip>` and push.
- [ ] Docs site deployed (Docs workflow).

## Announce (1.0 and minor releases)

- [ ] GitHub release notes, and an Announcements discussion.
- [ ] The posts in docs/dev/launch-posts.md, adapted.
