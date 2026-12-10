#!/usr/bin/env bash
# Fetch the waybar config corpus (NORE-25) listed in tests/corpus/manifest.tsv into
# tests/corpus/files/<id>/{config,style.css}. Every entry is pinned to a commit, so the corpus
# is reproducible; files are gitignored because most dotfiles repos carry no license.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
manifest="$root/tests/corpus/manifest.tsv"
dest="$root/tests/corpus/files"
mkdir -p "$dest"
ok=0 fail=0
while IFS=$'\t' read -r id repo commit config style _license; do
  [[ -z "$id" || "$id" == \#* ]] && continue
  mkdir -p "$dest/$id"
  if curl -fsSL "https://raw.githubusercontent.com/$repo/$commit/$config" -o "$dest/$id/config"; then
    ok=$((ok + 1))
  else
    echo "FAIL $repo $config" >&2; fail=$((fail + 1)); continue
  fi
  if [[ "$style" != "-" ]]; then
    curl -fsSL "https://raw.githubusercontent.com/$repo/$commit/$style" -o "$dest/$id/style.css" \
      || echo "warn: no style for $repo" >&2
  fi
done < "$manifest"
echo "fetched $ok configs into tests/corpus/files ($fail failed)"
[[ $fail -eq 0 ]]
