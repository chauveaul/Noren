# ADR-006: Plugin ABI: C ABI modules that return content, not widgets

- **Status:** Accepted
- **Date:** 2026-12-10
- **Tasks:** NORE-7

## Context

waybar's `cffi/<name>` modules are shared libraries exporting `wbcffi_version`, `wbcffi_init`,
`wbcffi_deinit`, `wbcffi_update`, `wbcffi_refresh(signal)` and `wbcffi_doaction(name)`.
`wbcffi_init` receives a `GtkContainer*` root widget to fill. noren has no GTK, so those binaries
can never load.

## Decision

A noren plugin is a `.dylib` exporting a C ABI shaped like waybar's, so porting a CFFI module is
mechanical. Plugins return **content**, not widgets:

```c
extern const size_t noren_plugin_version;          // = 1
typedef struct {
  void* host;                                      // opaque
  void (*queue_update)(void* host);                // thread-safe
  void (*set_content)(void* host, const char* json); // {"text","tooltip","class","percentage","alt"}
} noren_init_info;
void* noren_plugin_init(const noren_init_info*, const noren_config_entry* entries, size_t len);
void  noren_plugin_deinit(void* instance);
void  noren_plugin_update(void* instance);         // called on the module's worker task
void  noren_plugin_refresh(void* instance, int signal);
void  noren_plugin_doaction(void* instance, const char* action);
```

- `set_content` takes the same JSON as `custom` modules' `return-type: json`, so plugin output
  goes through the normal label, CSS and format pipeline.
- Config is `cffi/<name>` with `module_path`, exactly as waybar. The other keys are passed as
  `{key, json_value}` entries, like `wbcffi_config_entry`.
- Plugins run on worker tasks, never the main thread (ADR-003). A panic or abort in a plugin
  takes noren down, so this is documented as trusted code, like waybar's.
- Library validation (decided in M4, NORE-411): `Noren.app` is signed without the hardened
  runtime (ad-hoc, or the local "Noren Local Signing" certificate), so macOS doesn't enforce
  library validation and any plugin dylib loads; plugins don't need to be signed. A future
  notarized build (M6) must use the hardened runtime, and will carry
  `com.apple.security.cs.disable-library-validation` so plugins keep loading. That's the price
  of trusted native plugins, as in waybar; `custom` modules stay the sandbox-friendly option.
- Implemented in M4 with `dlopen` (no `libloading` dependency): `noren-modules/src/cffi.rs`,
  `crates/noren-plugin` (header, Rust trait + `export!` macro catching panics, C and Rust
  examples), tested end to end in `noren-modules/tests/cffi_plugins.rs`.

## Alternatives considered

- **Loading waybar CFFI binaries.** They link GTK and call GTK on the root widget.
- **WASM plugins.** Safer, but they need a runtime (wasmtime is ~10 MB), and waybar CFFI authors
  write C/Rust/Zig, not WASM.
- **No plugins, `custom` only.** `custom` with `exec` covers most needs; the ABI is for
  long-lived stateful modules. That's why this is M4, not M1.

## waybar behaviors we can't match

Plugins can't draw arbitrary widgets. Content is text, tooltip, classes and percentage, plus an
image via `custom`-style `{"image": path}` (an extension).

## Consequences

`noren-plugin` (a header + a Rust helper crate) ships with an example ported from waybar's
`cffi_example`.
