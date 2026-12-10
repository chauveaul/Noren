#!/bin/sh
# The active Focus (Do Not Disturb, Work, Sleep…) (NORE-414). Hides when none is on.
#   "custom/focus": {
#     "exec": "~/.config/noren/scripts/focus.sh", "return-type": "json", "interval": 5,
#     "format": "󰂛 {}", "on-click": "open x-apple.systempreferences:com.apple.Focus-Settings.extension"
#   }
# macOS keeps Focus state in ~/Library/DoNotDisturb, which needs Full Disk Access for
# Noren.app (System Settings → Privacy & Security → Full Disk Access); without it the module
# stays hidden. FOCUS_DB points elsewhere (tests). The class is the Focus's kind (.do-not-disturb, .work, .sleep, .personal…).
. "$(dirname "$0")/_lib.sh"
out=$(osascript -l JavaScript <<'JS' 2>/dev/null
ObjC.import('Foundation');
const env = $.NSProcessInfo.processInfo.environment;
const db = env.objectForKey('FOCUS_DB').isNil() ? '~/Library/DoNotDisturb/DB' : env.objectForKey('FOCUS_DB').js;
function read(p) {
  const s = $.NSString.stringWithContentsOfFileEncodingError($(p).stringByExpandingTildeInPath, 4, null);
  return s.isNil() ? null : JSON.parse(s.js);
}
const a = read(db + '/Assertions.json');
const records = a && a.data && a.data[0] && a.data[0].storeAssertionRecords;
if (records && records.length) {
  const id = records[0].assertionDetails.assertionDetailsModeIdentifier;
  const m = read(db + '/ModeConfigurations.json');
  const conf = m && m.data && m.data[0].modeConfigurations[id];
  const mode = conf ? conf.mode : {};
  const name = mode.name || 'Focus';
  const kind = (id.split('.').pop() || 'focus').replace(/[^a-z0-9]+/gi, '-').toLowerCase();
  name + '\t' + (kind === 'default' ? 'do-not-disturb' : kind);
} else { ''; }
JS
)
[ -n "$out" ] || exit 0
name=${out%%	*}
kind=${out##*	}
emit "$name" "Focus: $name" "$kind" "$kind"
