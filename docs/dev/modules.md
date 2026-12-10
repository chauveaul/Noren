# Writing a noren module

A module is a Tokio task on the worker runtime (`crates/noren-modules`). It reads data from macOS
or an external source, formats it with [`noren-format`], and pushes [`Content`] to the host over
a [`Publisher`]. AppKit and Core Animation never run inside a module — see
[ADR-003](../adr/003-threading.md).

The working template in [`crates/noren-modules/src/template.rs`](../../crates/noren-modules/src/template.rs)
compiles with `cargo test`, so it stays in step with the API. Copy it as a starting point.

## Lifecycle and registration

1. Implement `noren_modules::runtime::Module`:

```rust
pub trait Module: Send + 'static {
    fn run(self: Box<Self>, ctx: Ctx) -> BoxFuture;
}
```

`ctx` gives the module:
- `ctx.name` — the config key (`battery#bat2`, `custom/media`).
- `ctx.config` — the module's JSON object (`Value::Null` if absent).
- `ctx.output` — `{ name, connector }` for the display it belongs to.
- `ctx.publish(content)` — publishes the latest [`Content`]. The host coalesces updates per
  instance and drains on the main thread, at most once per main-loop turn.
- `ctx.commands` — an unbounded receiver of [`Command`]s (`Event`, `Action`, `Signal`,
  `Refresh`, `Set`, `SetValue`). When `recv()` returns `None`, the host dropped the instance
  (reload or shutdown): clean up and return.

2. Add a factory `pub fn create(config: &Value) -> Box<dyn Module>`.
3. Register the module in `IMPLEMENTED` in
   [`crates/noren-modules/src/lib.rs`](../../crates/noren-modules/src/lib.rs) under its cargo
   feature gate (the feature groups live in `crates/noren-modules/Cargo.toml` and `COMPILED`):

```rust
#[cfg(feature = "system")]
Registration {
    kind: "uptime",
    instancing: Instancing::Shared,
    factory: uptime::create,
},
```

Choose `Instancing` carefully:
- `Instancing::Shared` — one task serves every bar with the same `(name, config)` (e.g. `clock`,
  `cpu`, `battery`).
- `Instancing::PerOutput` — one task per display (e.g. `niri/workspaces`, `custom/*` where
  scripts read `$WAYBAR_OUTPUT_NAME`).

A reload diffs `(name, config, output)` keys and keeps unchanged tasks running with their state
intact.

## Common label options (`LabelConfig` / `LabelState`)

Every text module should embed `noren_modules::label::LabelConfig` (built once in `create`, so
every format string is parsed once) and keep a `LabelState` in `run`:

- **`format`, `format-<status>`, `format-<state>`, `format-<status>-<state>`** — resolved in
  waybar's order.
- **`format-alt` & `format-alt-click`** — call `state.handle_event(&self.label, &name)` on
  `Command::Event`; it returns `true` when `alt` flipped so you can re-publish immediately.
- **`format-icons`** — `self.label.icons.get(percentage, alt, max)` or `get_any(...)` matches
  waybar's string / percentage-bucketed array / alt-keyed object semantics.
- **`states`** — pass `lesser = true` for thresholds where lower is more severe (battery) and
  `false` where higher is more severe (cpu, memory, temperature). Passing `state_value` in
  `Render` picks the state class and `format-<state>` automatically.
- **`tooltip`, `tooltip-format`, `tooltip-format-<status>`** — rendered automatically when
  `tooltip` is true; `default_tooltip` sets the fallback when no `tooltip-format` is configured.
- **`escape`** — wrap untrusted dynamic strings (window titles, track names, script output) with
  `label::maybe_escape(&self.label, s)` before inserting them into `Args`.
- **Empty format hides the module** — `state.render(...)` sets `visible = !text.is_empty()`.
- **`on-update`** — spawned detached via `exec::spawn_detached` when configured.

Layout-affecting label options (`min-length`, `max-length`, `align`, `justify`, `rotate`,
`expand`) and pointer actions (`on-click*`, `on-scroll-*`, `actions`, `smooth-scrolling-threshold`)
are handled by the host; modules do not need to re-read them.

## Timers, wakeups and shared providers

- **Event-driven first.** Prefer macOS notifications, CoreAudio/IOKit callbacks, or WM IPC
  streams over polling whenever the OS provides events.
- **Polling (`schedule::Ticker`).** Read `interval` with `Ticker::interval_from(config, default)`.
  Pass `align = true` to snap ticks to wall-clock multiples (e.g. minute boundaries for `clock`).
  `Ticker` sleeps in bounded wall-clock steps so ticks recover promptly after Mac sleep/wake;
  also handle `Command::Refresh` (sent on wake and `noren msg update`).
- **Shared providers (`schedule::subscribe`).** When multiple module instances or bars read the
  same underlying source (e.g. one battery reader or one `host_statistics` sampler), share a
  ref-counted producer over a `tokio::sync::watch` channel:

```rust
let mut sub = noren_modules::schedule::subscribe("sys/battery", BatterySample::default(), |tx| async move {
    // Runs once while >= 1 subscriber holds `Subscription`; aborted when the last drops.
});
```

- **Blocking work.** Keep short syscalls inline; push anything that can block for milliseconds
  into `tokio::task::spawn_blocking`. Keep unsafe FFI / Objective-C behind safe functions in
  `crates/noren-macos`.
- **External commands.** Use `crates/noren-modules/src/exec.rs` so child processes inherit the
  resolved login-shell `PATH` and run in their own process group (cleaned up on abort/reload).

## Supervision and errors

Every module task runs under `runtime::supervise`. If a task panics, the supervisor logs the
error, publishes `Content::hidden()`, and restarts the module from `factory(&config)` with
exponential backoff (1 s doubling to 60 s, reset after 60 s of healthy uptime). Recoverable
errors should be logged (rate-limited or on state transitions) and reflected in CSS classes or
hidden output rather than panicking.

## Waybar parity and testing

- Match waybar 0.16.0's config keys, default `format`, CSS IDs (`#<module>`), and state classes.
  Check [`docs/parity.md`](../parity.md) and update `scripts/waybar-inventory.py` + `docs/parity.md`
  when parity changes.
- Keep formatting, state selection, and parsing platform-free so they can be unit-tested with
  `cargo test -p noren-modules`.
- Verify your feature group builds and passes tests on its own:

```sh
cargo test -p noren-modules --no-default-features --features <group>
cargo clippy --workspace --all-targets --all-features -- -D warnings
```
