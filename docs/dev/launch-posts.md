# Launch drafts (NORE-529, NORE-533)

Drafts for Lucas to adapt and post; nothing here is posted automatically. Screenshots:
`docs/themes/*.png`, `docs/assets/hero.gif`, `docs/assets/demo.mp4`, or your own bar
(`noren msg screenshot bar.png`).

## Beta testers (release candidate)

**Where:** a pinned Discussion (Announcements), r/unixporn comment threads, the makiwm README.

> **noren 1.0 release candidate: looking for testers**
>
> noren is a status bar for macOS that reads waybar's config and CSS. The release candidate is
> out, and before calling it 1.0 I'd like it on more Macs than mine: different displays
> (notch, external, several), window managers (makiwm, AeroSpace, yabai, none) and configs.
>
> ```
> brew install --cask chauveaul/tap/noren@beta
> noren migrate   # if you have a Linux waybar config
> open -a Noren
> ```
>
> What helps most: your config running, or not, with `noren doctor`'s output in an issue;
> anything that looks different from waybar; crashes (`~/Library/Logs/noren/crash-*.txt`).
> The beta runs a few weeks; 1.0 ships when the release-blocker list is empty.

## r/unixporn

**Title:** `[AeroSpace] noren: waybar's config and CSS, running natively on macOS` (use the WM
you screenshot with; the flair needs a screenshot or video post)

**Body (first comment):**

> I moved from Linux and missed my waybar, so I wrote **noren**, a native macOS bar that reads
> waybar's `config.jsonc` and `style.css` as they are: same modules, CSS ids and classes,
> `custom` scripts. It draws with AppKit + Core Animation (under 1% CPU), knows about the notch
> and the menu bar, and follows makiwm, AeroSpace, yabai or plain Spaces.
>
> - Theme in the screenshot: `<theme>` (`noren theme apply <theme>`), font: `<font>`
> - Config: `<link>`
> - noren: https://github.com/chauveaul/Noren · docs: https://chauveaul.github.io/Noren/
>
> `noren migrate` converts a Linux config (sway/Hyprland modules, pactl, brightnessctl…).

## r/macOS

**Title:** `I made noren, a free, open-source status bar for macOS that uses waybar's configs`

> noren is a menu-bar companion for people who like to customize: a native bar (not a web
> view) configured with JSON and CSS, compatible with waybar from Linux. Workspaces with
> AeroSpace/yabai or plain Spaces, battery, network, audio, media, CPU graphs, a tray that shows
> your menu-bar apps, notch-aware layout, light/dark, VoiceOver support. MIT, installs with
> Homebrew: `brew install --cask chauveaul/tap/noren`.
>
> It needs Accessibility for the tray and Location for the Wi-Fi name, only if you use those
> modules; `noren permissions` explains each. Feedback welcome!

## Show HN

**Title:** `Show HN: Noren – Waybar's config and CSS, as a native macOS status bar`

> Hi HN, I wrote noren after moving from a Linux desktop to a Mac. waybar is the status bar
> most Wayland users run; its config is JSON and its styling is GTK CSS. noren reads both
> unchanged and draws the bar with AppKit and Core Animation.
>
> Some parts that were fun to get right:
>
> - A GTK-CSS cascade and layout (taffy) in Rust, with waybar's node tree so existing
>   selectors match; 54 public waybar configs run in CI.
> - The tray: macOS has no StatusNotifierItem, so noren lists other apps' menu-bar extras
>   through Accessibility and draws them from a ScreenCaptureKit capture.
> - Window managers: makiwm speaks niri's IPC; AeroSpace, yabai and plain Spaces are adapted to
>   the same model, so waybar's `niri/workspaces` module works with all of them.
> - Energy: no wakeups while idle, polling pauses when the screen is locked, under 1% CPU.
>
> Docs: https://chauveaul.github.io/Noren/ · Code (MIT, Rust):
> https://github.com/chauveaul/Noren
>
> I'd love feedback, especially from people running waybar today.

## lobste.rs

**Title:** `noren: a waybar-compatible status bar for macOS` · tags: `mac`, `rust`, `show`

> A native macOS status bar that reads waybar's JSON config and GTK CSS. Rust, AppKit via
> objc2, Core Animation and CoreText for drawing, taffy for layout. The docs cover how waybar's
> Linux modules map onto macOS APIs, and the parity matrix lists every option and why the ones
> that can't exist don't.

## makiwm cross-link (pull request to makiwm, for Lucas to open)

**Title:** `README: mention noren as a status bar`

> makiwm speaks niri's IPC, so waybar's `niri/*` modules work with it through
> [noren](https://github.com/chauveaul/Noren), a waybar-compatible bar for macOS. Adds a
> "Status bar" section:
>
> ```markdown
> ## Status bar
>
> [noren](https://github.com/chauveaul/Noren) runs waybar configs on macOS and follows
> makiwm's workspaces and windows over its IPC (`niri/workspaces`, `niri/window`,
> `niri/language`). `brew install --cask chauveaul/tap/noren`.
> ```
