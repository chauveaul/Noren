#!/bin/sh
# Line coverage of the platform-free crates (NORE-470). CI gates it at 85 % with cargo-llvm-cov;
# locally this uses cargo-llvm-cov when installed, else Xcode's llvm-profdata/llvm-cov.
#   scripts/coverage.sh
set -eu
cd "$(dirname "$0")/.."
CRATES="-p noren-core -p noren-css -p noren-config -p noren-format -p noren-ipc"
if command -v cargo-llvm-cov >/dev/null 2>&1; then
  # shellcheck disable=SC2086
  exec cargo llvm-cov $CRATES --fail-under-lines 85 --summary-only
fi
OUT=target/coverage
rm -rf "$OUT/prof"
mkdir -p "$OUT/prof"
# shellcheck disable=SC2086
RUSTFLAGS="-C instrument-coverage" LLVM_PROFILE_FILE="$PWD/$OUT/prof/%p-%m.profraw" \
  CARGO_TARGET_DIR="$OUT/target" cargo test -q $CRATES >/dev/null
xcrun llvm-profdata merge -sparse "$OUT"/prof/*.profraw -o "$OUT/merged.profdata"
set --
for f in $(find "$OUT/target/debug/deps" -type f -perm +111 ! -name '*.d' ! -name '*.dylib' ! -name '*.rlib'); do
  set -- "$@" -object "$f"
done
xcrun llvm-cov report "$@" -instr-profile="$OUT/merged.profdata" \
  --ignore-filename-regex='(/\.cargo/|/rustc/|/tests/|/library/)' > "$OUT/report.txt"
awk '$1 ~ /\/src\// { split($1, a, "/"); l[a[1]] += $8; m[a[1]] += $9; L += $8; M += $9 }
  END { for (c in l) printf "%-14s %5.1f %% of %d lines\n", c, 100 * (l[c] - m[c]) / l[c], l[c];
        printf "total          %5.1f %%\n", 100 * (L - M) / L; exit (100 * (L - M) / L < 85) }' "$OUT/report.txt"
