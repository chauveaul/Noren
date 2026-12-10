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
    let request = to_request(args.request);

    let mut stream = UnixStream::connect(&path)
        .with_context(|| format!("is noren running? could not connect to {}", path.display()))?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.write_all(noren_ipc::encode_line(&request).as_bytes())?;

    let mut line = String::new();
    BufReader::new(&stream)
        .read_line(&mut line)
        .context("no reply from noren")?;
    if args.json {
        print!("{line}");
        return Ok(());
    }
    match noren_ipc::decode_line::<Reply>(&line)? {
        Reply::Ok(Response::Handled) => Ok(()),
        Reply::Ok(Response::Version(v)) => {
            println!("{v}");
            Ok(())
        }
        Reply::Err(e) => bail!("noren: {e}"),
    }
}

fn to_request(r: MsgRequest) -> Request {
    match r {
        MsgRequest::Version => Request::Version,
        MsgRequest::Reload => Request::Reload,
        MsgRequest::Toggle { bar } => Request::Toggle { bar },
        MsgRequest::Show { bar } => Request::Show { bar },
        MsgRequest::Hide { bar } => Request::Hide { bar },
        MsgRequest::SetMode { mode, bar } => Request::SetMode { bar, mode },
        MsgRequest::Signal { number } => Request::Signal { number },
    }
}
