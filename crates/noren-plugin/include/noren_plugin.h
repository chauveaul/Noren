/* noren native plugins (ADR-006): `cffi/<name>` modules as .dylib files.
 *
 * A plugin exports the functions below. noren calls them on the module's own thread (never the
 * main thread), one call at a time per instance. Content goes back through `set_content`, as the
 * same JSON a `custom` module prints with `"return-type": "json"`:
 *     {"text": "…", "alt": "…", "tooltip": "…", "class": "a b" or ["a", "b"], "percentage": 42}
 * so `format`, `format-icons`, `format-<alt>` and the rest work as for `custom`.
 *
 * Config: `"cffi/<name>": { "module_path": "~/path/libthing.dylib", ...anything else }`. Every key
 * but `module_path` is passed to `noren_plugin_init` as `{key, json}` with the value as JSON text.
 *
 * Plugins are trusted code: a crash in one takes noren down, as in waybar. Rust plugins built
 * with the `noren-plugin` crate catch panics at this boundary.
 */
#ifndef NOREN_PLUGIN_H
#define NOREN_PLUGIN_H

#include <stddef.h>

#define NOREN_PLUGIN_VERSION 1

typedef struct {
    /* Opaque; pass it back to the callbacks. */
    void *host;
    /* Asks noren to call `noren_plugin_update` soon. Any thread. */
    void (*queue_update)(void *host);
    /* Shows content (the JSON above, UTF-8, NUL-terminated). Any thread. */
    void (*set_content)(void *host, const char *json);
} noren_init_info;

typedef struct {
    const char *key;
    /* The value as JSON text: `"text"`, `42`, `true`, `[1, 2]`, … */
    const char *json;
} noren_config_entry;

/* The ABI version this plugin was built for: NOREN_PLUGIN_VERSION. */
extern const size_t noren_plugin_version;

/* Creates an instance (NULL on failure). `info` and `entries` live only during the call; copy
 * what you keep (the `info` callbacks and `host` pointer stay valid until deinit). */
void *noren_plugin_init(const noren_init_info *info, const noren_config_entry *entries, size_t len);
void noren_plugin_deinit(void *instance);
/* Called after queue_update, and once right after init. */
void noren_plugin_update(void *instance);
/* `noren msg signal N` with this module's `"signal": N`. */
void noren_plugin_refresh(void *instance, int signal);
/* An entry of the module's `actions` map fired (`noren msg action`, a click). */
void noren_plugin_doaction(void *instance, const char *action);

#endif
