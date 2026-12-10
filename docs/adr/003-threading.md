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

## Amendment (M2, NORE-212)

- **The hop is the main dispatch queue, not a `CFRunLoopSource`.** `MainSink` keeps the latest
  `Content` per instance in a mutex-guarded map and an "already scheduled" flag; the first
  publish after a drain enqueues one block with `dispatch_async(main)`, which drains the whole
  map. Same coalescing, no run-loop source to manage, and AppKit already services the main
  queue. If the app is busy (a re-entrant AppKit callback), the block reschedules itself.
- **Instances, not modules, own tasks.** A task is keyed by (config name, module config, output
  for per-output modules): a shared module (clock, cpu) runs once for every bar; a reload keeps
  tasks whose key didn't change. Each task runs under a supervisor that hides the module and
  restarts it with backoff (1 s doubling to 60 s) if it panics.
- **Timers** sleep in steps of at most 2 s against the wall clock (tokio's clock stops while
  the Mac sleeps), so a minute clock is right within a step of waking.
- **Shared providers:** data several instances need (one battery reader) is a ref-counted
  producer task with a `watch` channel, started by the first subscriber and stopped with the
  last (`noren_modules::schedule::subscribe`).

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
