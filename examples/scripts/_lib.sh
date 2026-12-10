# Shared helpers for the example scripts (sourced, not run).

# A JSON string: backslashes, quotes, tabs and newlines escaped.
json_str() {
  printf '%s' "$1" | sed -e 's/\\/\\\\/g' -e 's/"/\\"/g' -e 's/	/\\t/g' | awk 'BEGIN { ORS = "" } NR > 1 { print "\\n" } { print }'
}

# One waybar custom-module line: emit TEXT [TOOLTIP] [CLASS] [ALT] [PERCENTAGE].
emit() {
  printf '{"text":"%s","tooltip":"%s","class":"%s","alt":"%s"' \
    "$(json_str "$1")" "$(json_str "${2:-}")" "$(json_str "${3:-}")" "$(json_str "${4:-}")"
  [ -n "${5:-}" ] && printf ',"percentage":%s' "$5"
  printf '}\n'
}
