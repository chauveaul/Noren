//! `cffi/<name>` (NORE-406): native plugins built against `noren-plugin`'s
//! `include/noren_plugin.h` (ADR-006), loaded with `dlopen` from `module_path`.
//!
//! Each instance runs on its own thread: `noren_plugin_init`, then `update` whenever the plugin
//! calls `queue_update` (and once at start), `refresh(N)` on `noren msg signal N` matching the
//! module's `signal`, `doaction(name)` when an `actions` entry fires. Content arrives as
//! `custom`-style JSON through `set_content` and is rendered exactly like a `custom` module with
//! `return-type: json` (`format`, `format-icons`, `format-<alt>`, classes, tooltip).
//!
//! A version mismatch or a missing symbol leaves the module hidden with a warning. Plugins are
//! trusted code: a crash inside one ends noren (Rust plugins catch their panics).

use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::mpsc;

use serde_json::Value;

use crate::custom::{parse_json, CustomConfig};
use crate::label::LabelState;
use crate::runtime::{BoxFuture, Command, Content, Ctx, Module};

#[repr(C)]
struct InitInfo {
    host: *mut c_void,
    queue_update: extern "C" fn(*mut c_void),
    set_content: extern "C" fn(*mut c_void, *const c_char),
}

#[repr(C)]
struct Entry {
    key: *const c_char,
    json: *const c_char,
}

type InitFn = unsafe extern "C" fn(*const InitInfo, *const Entry, usize) -> *mut c_void;
type InstanceFn = unsafe extern "C" fn(*mut c_void);
type RefreshFn = unsafe extern "C" fn(*mut c_void, i32);
type ActionFn = unsafe extern "C" fn(*mut c_void, *const c_char);

/// The ABI version this host speaks.
pub const VERSION: usize = 1;

/// Requests to a plugin's thread.
enum Req {
    Update,
    Refresh(i32),
    Action(String),
    Stop,
}

/// What the callbacks reach through `host`.
struct HostCtx {
    req: mpsc::Sender<Req>,
    content: tokio::sync::mpsc::UnboundedSender<String>,
}

extern "C" fn queue_update(host: *mut c_void) {
    let _ = std::panic::catch_unwind(|| {
        if host.is_null() {
            return;
        }
        // SAFETY: `host` is the HostCtx the plugin thread keeps alive until after deinit.
        let ctx = unsafe { &*(host as *const HostCtx) };
        let _ = ctx.req.send(Req::Update);
    });
}

extern "C" fn set_content(host: *mut c_void, json: *const c_char) {
    let _ = std::panic::catch_unwind(|| {
        if host.is_null() || json.is_null() {
            return;
        }
        // SAFETY: as above; `json` is a NUL-terminated string valid for this call.
        let (ctx, s) = unsafe { (&*(host as *const HostCtx), CStr::from_ptr(json)) };
        let _ = ctx.content.send(s.to_string_lossy().into_owned());
    });
}

fn sym<T: Copy>(lib: *mut c_void, name: &CStr) -> Result<T, String> {
    // SAFETY: looking up a symbol in a handle we opened.
    let p = unsafe { libc::dlsym(lib, name.as_ptr()) };
    if p.is_null() {
        return Err(format!("missing symbol {}", name.to_string_lossy()));
    }
    // SAFETY: callers name the type the header declares for the symbol.
    Ok(unsafe { std::mem::transmute_copy::<*mut c_void, T>(&p) })
}

/// Loads the plugin and runs it until `Stop` (on this thread).
fn run_plugin(
    path: String,
    entries: Vec<(String, String)>,
    reqs: mpsc::Receiver<Req>,
    ctx: Box<HostCtx>,
) -> Result<(), String> {
    // NORE-482: a library others can write is code they could run as you.
    match noren_config::trust::check(std::path::Path::new(&path)) {
        noren_config::trust::Trust::Ok => {}
        noren_config::trust::Trust::Warn(w) => tracing::warn!("cffi: {w}"),
        noren_config::trust::Trust::Refuse(why) => return Err(why),
    }
    let c_path = CString::new(path.clone()).map_err(|e| e.to_string())?;
    // SAFETY: dlopen of a user-configured library (trusted code by design, ADR-006).
    let lib = unsafe { libc::dlopen(c_path.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
    if lib.is_null() {
        // SAFETY: dlerror returns a static string or null.
        let err = unsafe { libc::dlerror() };
        let msg = if err.is_null() {
            "dlopen failed".to_string()
        } else {
            // SAFETY: a NUL-terminated string from dlerror.
            unsafe { CStr::from_ptr(err) }
                .to_string_lossy()
                .into_owned()
        };
        return Err(msg);
    }
    let version: *const usize = sym(lib, c"noren_plugin_version")?;
    // SAFETY: the symbol is a `const size_t` per the header.
    let v = unsafe { *version };
    if v != VERSION {
        return Err(format!(
            "{path} is built for plugin ABI {v}, noren speaks {VERSION}"
        ));
    }
    let init: InitFn = sym(lib, c"noren_plugin_init")?;
    let deinit: InstanceFn = sym(lib, c"noren_plugin_deinit")?;
    let update: InstanceFn = sym(lib, c"noren_plugin_update")?;
    let refresh: RefreshFn = sym(lib, c"noren_plugin_refresh")?;
    let doaction: ActionFn = sym(lib, c"noren_plugin_doaction")?;

    let host = &*ctx as *const HostCtx as *mut c_void;
    let info = InitInfo {
        host,
        queue_update,
        set_content,
    };
    let c_entries: Vec<(CString, CString)> = entries
        .into_iter()
        .filter_map(|(k, v)| Some((CString::new(k).ok()?, CString::new(v).ok()?)))
        .collect();
    let raw: Vec<Entry> = c_entries
        .iter()
        .map(|(k, v)| Entry {
            key: k.as_ptr(),
            json: v.as_ptr(),
        })
        .collect();
    // SAFETY: info and entries live through the call, as the header promises.
    let instance = unsafe { init(&info, raw.as_ptr(), raw.len()) };
    if instance.is_null() {
        return Err(format!("{path}: noren_plugin_init returned NULL"));
    }
    // SAFETY: a live instance, used from this thread only.
    unsafe { update(instance) };
    for r in reqs {
        match r {
            // SAFETY: a live instance, one call at a time on this thread.
            Req::Update => unsafe { update(instance) },
            // SAFETY: as above.
            Req::Refresh(n) => unsafe { refresh(instance, n) },
            Req::Action(a) => {
                if let Ok(a) = CString::new(a) {
                    // SAFETY: as above; `a` outlives the call.
                    unsafe { doaction(instance, a.as_ptr()) }
                }
            }
            Req::Stop => break,
        }
    }
    // SAFETY: the instance isn't used again; `ctx` outlives this call (dropped after).
    unsafe { deinit(instance) };
    drop(ctx);
    // The library stays loaded: a plugin's threads may still be winding down.
    Ok(())
}

/// The config entries a plugin gets: every key but `module_path`, values as JSON text.
pub fn entries(config: &Value) -> Vec<(String, String)> {
    config
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, _)| *k != "module_path")
        .map(|(k, v)| (k.clone(), v.to_string()))
        .collect()
}

pub fn create(config: &Value) -> Box<dyn Module> {
    Box::new(Cffi {
        path: config.get("module_path").and_then(Value::as_str).map(|p| {
            match p.strip_prefix("~/") {
                Some(rest) => format!("{}/{rest}", std::env::var("HOME").unwrap_or_default()),
                None => p.to_string(),
            }
        }),
        entries: entries(config),
        custom: CustomConfig::from_config(config),
    })
}

struct Cffi {
    path: Option<String>,
    entries: Vec<(String, String)>,
    custom: CustomConfig,
}

impl Module for Cffi {
    fn run(self: Box<Self>, mut ctx: Ctx) -> BoxFuture {
        Box::pin(async move {
            let Some(path) = self.path.clone() else {
                tracing::warn!("cffi module without module_path");
                ctx.publish(Content::hidden());
                return;
            };
            let (req_tx, req_rx) = mpsc::channel();
            let (content_tx, mut content_rx) = tokio::sync::mpsc::unbounded_channel();
            let host = Box::new(HostCtx {
                req: req_tx.clone(),
                content: content_tx,
            });
            let entries = self.entries.clone();
            let p = path.clone();
            let spawned = std::thread::Builder::new()
                .name("noren-cffi".into())
                .spawn(move || {
                    if let Err(e) = run_plugin(p, entries, req_rx, host) {
                        tracing::warn!("cffi: {e}");
                    }
                });
            if let Err(e) = spawned {
                tracing::warn!("cffi: couldn't start {path}: {e}");
                return;
            }
            let mut state = LabelState::default();
            let mut last: Option<crate::custom::Output> = None;
            loop {
                tokio::select! {
                    json = content_rx.recv() => match json {
                        Some(j) => match parse_json(&j) {
                            Ok(out) => {
                                ctx.publish(self.custom.render(&out, &state));
                                last = Some(out);
                            }
                            Err(e) => tracing::warn!("cffi {path}: bad content {j:?}: {e}"),
                        },
                        // The plugin thread ended (load error or Stop).
                        None => {
                            ctx.publish(Content::hidden());
                            while ctx.commands.recv().await.is_some() {}
                            return;
                        }
                    },
                    cmd = ctx.commands.recv() => match cmd {
                        None => {
                            let _ = req_tx.send(Req::Stop);
                            return;
                        }
                        Some(Command::Signal(n)) if Some(n) == self.custom.signal => {
                            let _ = req_tx.send(Req::Refresh(n as i32));
                        }
                        Some(Command::Action(a)) => {
                            let _ = req_tx.send(Req::Action(a));
                        }
                        Some(Command::Refresh) => {
                            let _ = req_tx.send(Req::Update);
                        }
                        Some(Command::Event { name, .. }) => {
                            if state.handle_event(&self.custom.label, &name) {
                                if let Some(out) = &last {
                                    ctx.publish(self.custom.render(out, &state));
                                }
                            }
                        }
                        Some(_) => {}
                    },
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn config_entries_skip_module_path() {
        let e = entries(&json!({"module_path": "/x.dylib", "greeting": "hi", "n": 3}));
        let keys: Vec<&str> = e.iter().map(|(k, _)| k.as_str()).collect();
        assert!(!keys.contains(&"module_path"));
        assert!(e.contains(&("greeting".into(), "\"hi\"".into())));
        assert!(e.contains(&("n".into(), "3".into())));
    }
}
