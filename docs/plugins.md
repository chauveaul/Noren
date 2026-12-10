# Native plugins (`cffi/<name>`)

For long-lived modules that a `custom` script can't express well, noren loads native plugins:
`.dylib` files exporting the C ABI in `crates/noren-plugin/include/noren_plugin.h` (ADR-006). It's
waybar's CFFI idea, but plugins return content (`custom`-style JSON) instead of drawing GTK
widgets, so `format`, `format-icons`, `format-<alt>`, classes and tooltips work as for `custom`.

```jsonc
"modules-right": ["cffi/hello"],
"cffi/hello": {
    "module_path": "~/.config/noren/plugins/libhello.dylib",
    "greeting": "hi",                        // every other key is passed to the plugin as JSON
    "format": "{} ",
    "actions": { "on-click": "bump" },       // -> noren_plugin_doaction("bump")
    "signal": 8                              // noren msg signal 8 -> noren_plugin_refresh(8)
}
```

## In C

```sh
xcrun clang -dynamiclib -I crates/noren-plugin/include crates/noren-plugin/examples/hello.c -o libhello.dylib
```

`examples/hello.c` shows the whole ABI: `noren_plugin_version`, `init` (copy the `info`
callbacks), `update` (call `set_content` with JSON), `refresh`, `doaction`, `deinit`.

## In Rust

```toml
[lib]
crate-type = ["cdylib"]
[dependencies]
noren-plugin = { path = "…/noren/crates/noren-plugin" }
serde_json = "1"
```

Implement `noren_plugin::Plugin` and call `noren_plugin::export!(MyPlugin);`
(`examples/hello.rs`). The macro catches panics at the boundary, and `Host` is `Send + Sync`,
so background threads can call `queue_update()`.

## Rules

- noren calls a plugin on the module's own thread, one call at a time; `queue_update` and
  `set_content` may be called from any thread.
- Plugins are trusted code: a crash in C code ends noren. `Noren.app` doesn't use the hardened
  runtime, so unsigned plugins load (see ADR-006 for notarized builds).
- A plugin built for another ABI version is refused with a warning, and the module hides.
