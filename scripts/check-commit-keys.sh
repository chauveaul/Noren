#!/bin/sh
# Every commit subject names its tracking key, `NORE-<n>` (CLAUDE.md, NORE-499): the changelog
# (cliff.toml) and OctopusMap rely on it. Merges, Dependabot and the release bot are exempt.
#   scripts/check-commit-keys.sh <rev-range>     # CI: the pushed or PR range
#   scripts/check-commit-keys.sh --message <file> # the commit-msg hook
set -eu
# A NORE key, or an issue number (`#42`) from contributors outside the tracker.
ok() { printf '%s\n' "$1" | grep -qE '(^|[^A-Z])NORE-[0-9]+|(^|[ (])#[0-9]+' ; }
exempt() { printf '%s\n' "$1" | grep -qE '^(Merge |Bump |Update .* to [0-9]|Revert )'; }
if [ "${1:-}" = --message ]; then
  subject=$(grep -v '^#' "$2" | head -1)
  if ok "$subject" || exempt "$subject"; then exit 0; fi
  echo "commit-msg: put the tracking key in the subject, e.g. 'NORE-123: what changed'" >&2
  exit 1
fi
bad=0
git log --format='%H%x09%an%x09%s' "${1:?range}" | while IFS='	' read -r sha author subject; do
  case "$author" in *'[bot]'|'noren release') continue ;; esac
  if ! ok "$subject" && ! exempt "$subject"; then
    echo "::error::$sha has no NORE key: $subject" >&2
    echo bad
  fi
done | grep -q bad && bad=1
exit $bad
