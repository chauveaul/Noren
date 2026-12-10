//! Loading a config file with its `include`s (NORE-196), as waybar's `Config::setupConfig`
//! does:
//!
//! - `include` is a path or an array of paths, on the top-level object or on each bar of an
//!   array config. Paths expand `~`, variables and globs, relative to the including file.
//! - Included files are merged into the including object, which wins: a key is only copied
//!   when it's missing, and objects present on both sides merge recursively. Earlier includes
//!   win over later ones.
//! - Includes nest. Cycles are reported (waybar gives up after 100 levels).

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::expand::expand_path;
use crate::jsonc;

/// waybar aborts past this include depth.
const MAX_DEPTH: usize = 100;

/// A config that failed to load: the file, and where in it, if known.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{}{}: {message}", path.display(), position.map(|(l, c)| format!(":{l}:{c}")).unwrap_or_default())]
pub struct LoadError {
    pub path: PathBuf,
    pub position: Option<(usize, usize)>,
    pub message: String,
}

/// A loaded config.
#[derive(Debug, Clone, PartialEq)]
pub struct Loaded {
    /// The merged config: an object (one bar) or an array (several bars).
    pub value: Value,
    /// Every file read, the main one first: what a watcher should watch.
    pub files: Vec<PathBuf>,
    /// Problems that didn't stop loading (a missing include, trailing data, a cycle).
    pub warnings: Vec<String>,
}

/// Parses config text that isn't in a file (the bundled default, tests).
pub fn parse_str(src: &str, origin: &Path) -> Result<Value, LoadError> {
    let (v, _) = jsonc::parse(src).map_err(|e| LoadError {
        path: origin.to_path_buf(),
        position: Some((e.line, e.column)),
        message: e.message,
    })?;
    Ok(v)
}

/// Loads `path` and resolves its includes. Only the main file failing to read or parse is an
/// error; a broken include is a warning (waybar throws, but a bar without that include beats
/// no bar).
pub fn load(path: &Path, var: &dyn Fn(&str) -> Option<String>) -> Result<Loaded, LoadError> {
    let mut l = Loader {
        files: vec![],
        warnings: vec![],
        stack: vec![],
        var,
    };
    let value = l.file(path, 0)?;
    Ok(Loaded {
        value,
        files: l.files,
        warnings: l.warnings,
    })
}

struct Loader<'a> {
    files: Vec<PathBuf>,
    warnings: Vec<String>,
    /// The include chain being resolved, for cycle detection.
    stack: Vec<PathBuf>,
    var: &'a dyn Fn(&str) -> Option<String>,
}

impl Loader<'_> {
    fn file(&mut self, path: &Path, depth: usize) -> Result<Value, LoadError> {
        let err = |position, message: String| LoadError {
            path: path.to_path_buf(),
            position,
            message,
        };
        if depth > MAX_DEPTH {
            return Err(err(None, "includes nested too deep (a cycle?)".into()));
        }
        // NORE-482: a file others can write could make noren run anything.
        match crate::trust::check(path) {
            crate::trust::Trust::Ok => {}
            crate::trust::Trust::Warn(w) => self.warnings.push(w),
            crate::trust::Trust::Refuse(why) => return Err(err(None, why)),
        }
        let src = std::fs::read_to_string(path).map_err(|e| err(None, e.to_string()))?;
        if !self.files.iter().any(|f| f == path) {
            self.files.push(path.to_path_buf());
        }
        let (mut value, trailing) =
            jsonc::parse(&src).map_err(|e| err(Some((e.line, e.column)), e.message))?;
        if trailing {
            self.warnings.push(format!(
                "{}: ignoring text after the config value",
                path.display()
            ));
        }
        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        self.stack.push(canonical);
        let base = path.parent().map(Path::to_path_buf);
        match &mut value {
            Value::Array(bars) => {
                for bar in bars {
                    self.includes(bar, base.as_deref(), depth);
                }
            }
            v => self.includes(v, base.as_deref(), depth),
        }
        self.stack.pop();
        Ok(value)
    }

    /// Resolves `obj["include"]` into `obj`.
    fn includes(&mut self, obj: &mut Value, base: Option<&Path>, depth: usize) {
        let list: Vec<String> = match obj.get("include") {
            Some(Value::String(s)) => vec![s.clone()],
            Some(Value::Array(a)) => a
                .iter()
                .filter_map(|v| {
                    let s = v.as_str().map(str::to_owned);
                    if s.is_none() {
                        self.warnings
                            .push(format!("`include` entries must be strings, not {v}"));
                    }
                    s
                })
                .collect(),
            None => return,
            Some(other) => {
                self.warnings.push(format!(
                    "`include` must be a string or an array, not {other}"
                ));
                return;
            }
        };
        for entry in list {
            let paths = expand_path(&entry, base, self.var);
            if paths.is_empty() {
                self.warnings
                    .push(format!("include {entry:?} matches no file"));
            }
            for p in paths {
                let canonical = p.canonicalize().unwrap_or_else(|_| p.clone());
                if self.stack.contains(&canonical) {
                    self.warnings.push(format!(
                        "include cycle: {} includes itself; skipping",
                        p.display()
                    ));
                    continue;
                }
                match self.file(&p, depth + 1) {
                    Ok(included) => merge(obj, included, &mut self.warnings, &p),
                    Err(e) => self.warnings.push(format!("include skipped: {e}")),
                }
            }
        }
    }
}

/// waybar's `mergeConfig`: copies keys missing from `into`, recursing into objects present on
/// both sides.
fn merge(into: &mut Value, from: Value, warnings: &mut Vec<String>, path: &Path) {
    match (into, from) {
        (into @ Value::Null, from) => *into = from,
        (Value::Object(a), Value::Object(b)) => merge_objects(a, b),
        (_, from) => warnings.push(format!(
            "{}: can't merge {} into a bar object; skipping",
            path.display(),
            if from.is_array() {
                "an array"
            } else {
                "a non-object"
            }
        )),
    }
}

fn merge_objects(a: &mut serde_json::Map<String, Value>, b: serde_json::Map<String, Value>) {
    for (k, v) in b {
        match (a.get_mut(&k), v) {
            (Some(Value::Object(x)), Value::Object(y)) => merge_objects(x, y),
            (Some(_), _) => {}
            (None, v) => {
                a.insert(k, v);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Dir(PathBuf);
    impl Dir {
        fn new(name: &str) -> Dir {
            let d = std::env::temp_dir().join(format!("noren-load-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Dir(d)
        }
        fn write(&self, name: &str, body: &str) -> PathBuf {
            let p = self.0.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, body).unwrap();
            p
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn no_env(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn including_file_wins_and_objects_merge() {
        let d = Dir::new("merge");
        let main = d.write(
            "config",
            r#"{ "include": ["modules.json", "more/*.json"], "height": 30,
                 "clock": {"format": "{:%H}"} }"#,
        );
        d.write(
            "modules.json",
            r#"{ "height": 99, "position": "bottom",
                 "clock": {"format": "ignored", "interval": 1}, "cpu": {"interval": 5} }"#,
        );
        d.write("more/a.json", r#"{ "position": "left", "spacing": 2 }"#);
        d.write("more/b.json", r#"{ "spacing": 9, "name": "b" }"#);
        let l = load(&main, &no_env).unwrap();
        assert!(l.warnings.is_empty(), "{:?}", l.warnings);
        assert_eq!(l.value["height"], json!(30));
        assert_eq!(l.value["position"], json!("bottom"), "earlier include wins");
        assert_eq!(l.value["spacing"], json!(2), "globs are sorted");
        assert_eq!(l.value["name"], json!("b"));
        assert_eq!(l.value["clock"], json!({"format": "{:%H}", "interval": 1}));
        assert_eq!(l.value["cpu"], json!({"interval": 5}));
        assert_eq!(l.files.len(), 4);
        assert_eq!(l.files[0], main);
    }

    #[test]
    fn nested_includes_arrays_and_vars() {
        let d = Dir::new("nested");
        let main = d.write(
            "config",
            r#"[ {"name": "a", "include": "$THEME/base.json"}, {"name": "b"} ]"#,
        );
        d.write(
            "dark/base.json",
            r#"{"include": "deeper.json", "layer": "top"}"#,
        );
        d.write("dark/deeper.json", r#"{"layer": "bottom", "spacing": 4}"#);
        let env = |k: &str| (k == "THEME").then(|| "dark".to_string());
        let l = load(&main, &env).unwrap();
        assert_eq!(
            l.value,
            json!([{"name": "a", "include": "$THEME/base.json", "layer": "top", "spacing": 4,
                    }, {"name": "b"}])
        );
    }

    #[test]
    fn cycles_missing_files_and_errors() {
        let d = Dir::new("cycle");
        let main = d.write(
            "config",
            r#"{"include": ["a.json", "missing.json", "bad.json"]}"#,
        );
        d.write("a.json", r#"{"include": "config", "x": 1}"#);
        d.write("bad.json", "{ nope }");
        let l = load(&main, &no_env).unwrap();
        assert_eq!(l.value["x"], json!(1));
        assert_eq!(l.warnings.len(), 3, "{:?}", l.warnings);
        assert!(l.warnings[0].contains("cycle"));
        assert!(l.warnings[2].contains("bad.json:1:"), "{}", l.warnings[2]);

        let broken = d.write("broken", "{\n \"a\": 1\n \"b\": 2 }");
        let e = load(&broken, &no_env).unwrap_err();
        assert_eq!(e.position.map(|p| p.0), Some(3));
        assert!(e
            .to_string()
            .starts_with(&format!("{}:3:", broken.display())));
        assert!(load(&d.0.join("nope"), &no_env).is_err());
    }
}
