//! A minimal client for niri's IPC, which makiwm speaks (`$MAKIWM_SOCKET`, `$NIRI_SOCKET`):
//! one JSON request line, one reply line. Used here to name displays the way makiwm does
//! (NORE-72), so `"output"` in the config can use makiwm's output names.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;

/// The socket: `$MAKIWM_SOCKET`, else `$NIRI_SOCKET`.
pub fn socket_path() -> Option<PathBuf> {
    ["MAKIWM_SOCKET", "NIRI_SOCKET"]
        .iter()
        .find_map(|k| std::env::var_os(k).filter(|v| !v.is_empty()))
        .map(PathBuf::from)
}

/// Sends one request (`"Outputs"`, `{"Action": …}`) and returns the reply's `Ok` value.
pub fn request(req: &Value) -> Option<Value> {
    let path = socket_path()?;
    let mut s = UnixStream::connect(path).ok()?;
    s.set_read_timeout(Some(Duration::from_millis(500))).ok()?;
    s.set_write_timeout(Some(Duration::from_millis(500))).ok()?;
    let mut line = req.to_string();
    line.push('\n');
    s.write_all(line.as_bytes()).ok()?;
    let mut reply = String::new();
    BufReader::new(&s).read_line(&mut reply).ok()?;
    let v: Value = serde_json::from_str(&reply).ok()?;
    v.get("Ok").cloned()
}

/// An output as the compositor names and places it (logical, top-left origin).
#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    pub name: String,
    pub model: String,
    pub rect: Option<(f64, f64, f64, f64)>,
}

/// Parses an `Outputs` reply.
pub fn parse_outputs(ok: &Value) -> Vec<Output> {
    let Some(map) = ok.get("Outputs").and_then(Value::as_object) else {
        return vec![];
    };
    let mut out: Vec<Output> = map
        .iter()
        .map(|(key, o)| {
            let s = |k: &str| {
                o.get(k)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string()
            };
            let name = Some(s("name"))
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| key.clone());
            let rect = o.get("logical").and_then(|l| {
                let f = |k: &str| l.get(k).and_then(Value::as_f64);
                Some((f("x")?, f("y")?, f("width")?, f("height")?))
            });
            Output {
                name,
                model: s("model"),
                rect,
            }
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// The connected outputs, or empty when no compositor answers.
pub fn outputs() -> Vec<Output> {
    request(&Value::String("Outputs".into()))
        .map(|ok| parse_outputs(&ok))
        .unwrap_or_default()
}

/// The output matching a display at `frame` (global, top-left origin) named `name`: same
/// logical rect, else the same name or model.
pub fn match_output<'a>(
    outputs: &'a [Output],
    frame: (f64, f64, f64, f64),
    name: &str,
) -> Option<&'a Output> {
    let close = |a: f64, b: f64| (a - b).abs() < 1.0;
    outputs
        .iter()
        .find(|o| {
            o.rect.is_some_and(|r| {
                close(r.0, frame.0)
                    && close(r.1, frame.1)
                    && close(r.2, frame.2)
                    && close(r.3, frame.3)
            })
        })
        .or_else(|| outputs.iter().find(|o| o.name == name || o.model == name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parse_and_match() {
        let ok = json!({"Outputs": {
            "Built-in Retina Display": {"name": "Built-in Retina Display", "model": "Built-in Retina Display",
                "logical": {"x": 0, "y": 0, "width": 1800, "height": 1169, "scale": 2.0}},
            "DP-1": {"name": "DP-1", "model": "DELL U2723QE",
                "logical": {"x": 1800, "y": -200, "width": 2560, "height": 1440}},
            "HDMI-A-1": {"name": "HDMI-A-1", "model": "LG", "logical": null}
        }});
        let outs = parse_outputs(&ok);
        assert_eq!(outs.len(), 3);
        assert_eq!(
            match_output(&outs, (1800.0, -200.0, 2560.0, 1440.0), "DELL U2723QE (1)")
                .unwrap()
                .name,
            "DP-1"
        );
        assert_eq!(
            match_output(&outs, (0.0, 0.0, 1800.0, 1169.0), "x")
                .unwrap()
                .name,
            "Built-in Retina Display"
        );
        assert_eq!(
            match_output(&outs, (9.0, 9.0, 9.0, 9.0), "LG")
                .unwrap()
                .name,
            "HDMI-A-1"
        );
        assert!(match_output(&outs, (9.0, 9.0, 9.0, 9.0), "nope").is_none());
        assert!(parse_outputs(&json!({"Workspaces": []})).is_empty());
    }
}
