// A C noren plugin, after waybar's cffi_example: counts updates and clicks.
//   xcrun clang -dynamiclib -I../include hello.c -o libhello.dylib
//   "cffi/hello": {"module_path": "~/libhello.dylib", "greeting": "hi", "actions": {"on-click": "bump"}}
#include "noren_plugin.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

const size_t noren_plugin_version = NOREN_PLUGIN_VERSION;

typedef struct {
    noren_init_info info;
    char greeting[64];
    int updates, clicks;
} hello;

void *noren_plugin_init(const noren_init_info *info, const noren_config_entry *entries, size_t len) {
    hello *h = calloc(1, sizeof *h);
    h->info = *info;
    strcpy(h->greeting, "hello");
    for (size_t i = 0; i < len; i++) {
        // Values are JSON: a string arrives quoted.
        if (strcmp(entries[i].key, "greeting") == 0 && entries[i].json[0] == '"') {
            snprintf(h->greeting, sizeof h->greeting, "%s", entries[i].json + 1);
            char *end = strrchr(h->greeting, '"');
            if (end) *end = 0;
        }
    }
    return h;
}

void noren_plugin_deinit(void *instance) { free(instance); }

void noren_plugin_update(void *instance) {
    hello *h = instance;
    h->updates++;
    char json[256];
    snprintf(json, sizeof json,
             "{\"text\": \"%s %d/%d\", \"tooltip\": \"updates/clicks\", \"class\": \"%s\"}",
             h->greeting, h->updates, h->clicks, h->clicks ? "clicked" : "idle");
    h->info.set_content(h->info.host, json);
}

void noren_plugin_refresh(void *instance, int signal) {
    hello *h = instance;
    h->info.queue_update(h->info.host);
}

void noren_plugin_doaction(void *instance, const char *action) {
    hello *h = instance;
    if (strcmp(action, "bump") == 0) h->clicks++;
    h->info.queue_update(h->info.host);
}
