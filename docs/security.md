# Security (NORE-481)

noren runs as you, all day, and does what its config says. This is what it trusts, what it
exposes, and how that's kept tight.

## Threat model

| Asset or entry point | Who can reach it | What could go wrong | Mitigation |
|---|---|---|---|
| Config, `include`d files | You (and anyone who can write them) | `exec`, `on-click` and friends run commands as you | Files others can write are refused (world-writable, or in a world-writable non-sticky directory) or warned about (group-writable, another user's): `noren_config::trust`, like ssh's `StrictModes` (NORE-482) |
| cffi plugins (`module_path`) | Same | Native code in noren's process | Same check before `dlopen`; plugins are trusted code by design (ADR-006) |
| Style sheets | Same | Only looks (no commands); `@import` reads files | Parsing is fuzzed; a bad sheet keeps the last good one |
| IPC socket (`noren msg`) | Your user only: mode 0600 in your per-user `$TMPDIR` | Another local user driving the bar | Socket permissions; requests can only run commands the config already names (`signal`, `update`, `action`) or set text (`set`, shown as Pango markup, which can style but not run anything) |
| Module output (scripts, window titles, media titles, Wi-Fi names) | Apps and websites you use | Markup injection into the bar | Markup is parsed by noren's own strict Pango subset: an unknown tag (links, images) makes the whole label plain text; no markup loads anything |
| Private frameworks (MediaRemote, DisplayServices, …) | Apple | Symbols vanishing | `dlopen` at runtime, checked symbols, modules degrade (ADR-008) |
| Logs, crash reports | Your user (`~/Library/Logs/noren`) | Leaking what the bar shows | Logs carry no module output at `info`; os_log gets warnings and errors only (marked public: they hold paths and module names, not content). Crash reports hold a backtrace and the panic message |
| Network | — | — | noren listens on nothing and calls no servers; modules read local state, and scripts you configure do what they do |

Not in scope: a process already running as you. It can edit your config, attach to noren or
replace the binary; macOS's TCC grants are the boundary there.

## Permissions

macOS privacy permissions are asked lazily, by the module that needs them, and each is
optional: see [permissions.md](permissions.md).

## Entitlements (NORE-484)

noren isn't sandboxed: it reads other apps' windows and menu-bar extras, drives `aerospace` and
`yabai`, and runs your scripts, none of which the App Sandbox allows. Local builds are signed
without the hardened runtime. A notarized release needs it, with exactly these entitlements
(`packaging/noren.entitlements`, `NOREN_HARDENED=1 scripts/bundle.sh`):

| Entitlement | Why |
|---|---|
| `com.apple.security.cs.disable-library-validation` | cffi plugins are your dylibs, not signed by Noren's team |
| `com.apple.security.personal-information.location` | the Wi-Fi name is location data |
| `com.apple.security.automation.apple-events` | scripts that ask other apps for information |

Not needed: JIT, unsigned executable memory, DYLD variables, microphone or camera (privacy
reads the system's in-use state; cava's process tap is covered by its own permission).
Checked: a hardened build runs the full daily config, including the private-framework modules
and Location.
