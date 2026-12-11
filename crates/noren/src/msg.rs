//! `noren msg`: send one request to the running bar and print the reply.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use noren_ipc::{Reply, Request, Response};

use crate::cli::{MsgArgs, MsgRequest};

pub fn run(args: MsgArgs) -> Result<()> {
    let path = args
        .socket
        .clone()
        .unwrap_or_else(noren_ipc::default_socket_path);
    let request = to_request(args.request)?;
    let subscribe = request == Request::Subscribe;

    let mut stream = UnixStream::connect(&path)
        .with_context(|| format!("is noren running? could not connect to {}", path.display()))?;
    if !subscribe {
        stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    }
    stream.write_all(noren_ipc::encode_line(&request).as_bytes())?;

    let mut reader = BufReader::new(&stream);
    let mut line = String::new();
    reader.read_line(&mut line).context("no reply from noren")?;
    if line.is_empty() {
        bail!("noren closed the connection");
    }
    if args.json && !subscribe {
        print!("{line}");
        return Ok(());
    }
    match noren_ipc::decode_line::<Reply>(&line)? {
        Reply::Ok(r) => print_response(r),
        Reply::Err(e) => bail!("noren: {e}"),
    }
    if subscribe {
        let out = std::io::stdout();
        for line in reader.lines() {
            let line = line?;
            let mut o = out.lock();
            writeln!(o, "{line}")?;
            o.flush()?;
        }
    }
    Ok(())
}

fn print_response(r: Response) {
    match r {
        Response::Handled | Response::Subscribed => {}
        Response::Version(v) => println!("{v}"),
        Response::Protocol(p) => println!("{p}"),
        Response::Tree(t) => print!("{t}"),
        Response::Modules(ms) => {
            for m in ms {
                let shown = if m.visible { "" } else { " (hidden)" };
                println!(
                    "{:<28} {:?}{shown}  [{}]  {}/min",
                    m.name,
                    m.text,
                    m.bars.join(", "),
                    m.updates_per_minute
                );
            }
        }
        Response::State(s) => {
            println!("{}", serde_json::to_string_pretty(&s).unwrap_or_default());
        }
    }
}

fn to_request(r: MsgRequest) -> Result<Request> {
    Ok(match r {
        MsgRequest::Version => Request::Version,
        MsgRequest::Protocol => Request::Protocol,
        MsgRequest::Reload => Request::Reload,
        MsgRequest::Toggle { bar } => Request::Toggle { bar },
        MsgRequest::Show { bar } => Request::Show { bar },
        MsgRequest::Hide { bar } => Request::Hide { bar },
        MsgRequest::SetMode { mode, bar } => Request::SetMode { bar, mode },
        MsgRequest::Signal { number } => Request::Signal { number },
        MsgRequest::Debug { state } => Request::Debug {
            layout: state == "on",
        },
        MsgRequest::Update { module } => Request::Update { module },
        MsgRequest::Screenshot { path, bar } => Request::Screenshot {
            path: std::path::absolute(&path)
                .unwrap_or(path)
                .to_string_lossy()
                .into_owned(),
            bar,
        },
        MsgRequest::Set { module, value } => Request::Set {
            module,
            value: set_value(&value)?,
        },
        MsgRequest::Action { module, action } => Request::Action { module, action },
        MsgRequest::Menu { module, bar } => Request::Menu { module, bar },
        MsgRequest::List => Request::List,
        MsgRequest::State => Request::State,
        MsgRequest::Inspect { bar, selectors } => Request::Inspect { bar, selectors },
        MsgRequest::Subscribe => Request::Subscribe,
    })
}

/// A JSON object as given, or plain text as `{"text": …}`.
fn set_value(s: &str) -> Result<serde_json::Value> {
    let t = s.trim_start();
    if t.starts_with('{') {
        let v: serde_json::Value = serde_json::from_str(s).context("the value isn't valid JSON")?;
        return Ok(v);
    }
    Ok(serde_json::json!({ "text": s }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_values() {
        assert_eq!(set_value("hi").unwrap(), serde_json::json!({"text": "hi"}));
        assert_eq!(
            set_value(r#"{"text": "a", "class": "b"}"#).unwrap()["class"],
            "b"
        );
        assert!(set_value("{nope").is_err());
    }
}
