# ADR-003: Threading: AppKit on main, tokio workers, one update channel

- **Status:** Accepted
- **Date:** 2026-12-10
- **Tasks:** NORE-4

## Context

AppKit and Core Animation objects may only be touched on the main thread. Modules poll (cpu,
memory), block on syscalls or sockets (niri IPC, mpd), spawn scripts (`custom`), or subscribe
to system notifications (CoreAudio, IOKit, NSWorkspace). waybar uses a thread per module plus
Glib::Dispatcher.

## Decision

- **Main thread:** the `NSApplication` run loop. It owns every `NSPanel`, layer, `NSMenu` and
  tooltip, and the layout/style engines. Code that touches UI takes a `MainThreadMarker`
  (enforced by objc2's types).
- **Workers:** a multi-thread `tokio` runtime (2 worker threads, plus `spawn_blocking` for
  syscalls and IOKit). Each module instance is a task that owns its state and emits
  `ModuleUpdate { id, text, tooltip, classes, percentage, … }`.
- **Update channel:** an `std::sync::mpsc`-like MPSC queue into the main thread, drained by a
  `CFRunLoopSource` that workers signal with `CFRunLoopSourceSignal` + `CFRunLoopWakeUp`.
  Updates are **coalesced per module** (last write wins) so a burst redraws once.
- **Callback-based system APIs** (CoreAudio property listeners, IOKit notifications,
  `NSWorkspace`/`NSDistributedNotificationCenter`):
  - Those that must register on a run loop register on the main one and forward into the
    module's task through a tokio channel.
  - Those that deliver on their own queue (CoreAudio's dispatch queue) send directly.
- **Clicks and scrolls** go the other way: main → module task through a per-module command
  channel (`on-click` commands themselves are spawned by a shared process supervisor, not
  the main thread).
- **Timers:** module intervals are tokio intervals aligned to wall-clock boundaries for `clock`
  (next whole second or minute). There is no global tick.

## Alternatives considered

- **GCD only (`dispatch_async` everywhere).** Fine for the UI hop, but there's no ecosystem for
  sockets, processes and timers. tokio gives us `process`, `net::UnixStream` and timers for free.
- **Thread per module (waybar).** Simple, but 30 idle threads with their own stacks;
  tokio tasks are cheaper.
- **Everything on the main run loop.** A slow script or a hung socket would freeze the bar.

## waybar behaviors we can't match

None user-visible. Module update ordering is per module, as in waybar.

## Consequences

- Module code is `Send` and never sees AppKit types; that keeps `noren-modules` testable.
- The update struct is the contract between modules and rendering; changing it touches every
  module.
