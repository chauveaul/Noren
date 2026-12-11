On macOS this module follows whichever workspace source is running: **makiwm** (its
niri-compatible socket), **AeroSpace**, **yabai**, or plain **macOS Spaces**. Same options,
same CSS (`button.focused`, `.active`, `.urgent`, `.empty`). Clicks switch workspaces through
that backend. See [Window managers](../window-managers.md).

With `workspace-taskbar`, noren adds two options: `show-label` keeps the workspace number next
to the app icons, and `hide-duplicates` shows each app once (simple-bar's
`hideDuplicateAppsInSpaces`). The icon then stands for the app's focused window, and its
tooltip lists every window's title.
