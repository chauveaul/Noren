//! The bar's side of the control socket (NORE-393, ADR-005), signals (NORE-399) and the
//! process lifecycle around them (NORE-102).
//!
//! - One instance per socket path: an exclusive `flock` on `<socket>.lock`; a second
//!   `noren` exits with a message (set `NOREN_SOCKET` to run another).
//! - The socket is created with mode 0600 (umask during bind), and connections from another
//!   user are refused (peer credentials).
//! - Requests are answered on the main thread; `subscribe` streams events until the client
//!   goes away.
//! - SIGUSR1 / SIGUSR2 do what `on-sigusr1` / `on-sigusr2` say (toggle / reload by default);
//!   SIGINT, SIGTERM and SIGHUP shut down cleanly: module scripts are killed with their process
//!   groups and the socket is removed.

use std::fs::File;
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use anyhow::{bail, Context, Result};
use noren_ipc::{Event, Reply, Request, Response};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{mpsc, oneshot};

use crate::bars::with_app;

/// The instance lock, held for the life of the process.
static LOCK: OnceLock<File> = OnceLock::new();
static SOCKET: OnceLock<PathBuf> = OnceLock::new();

fn lock_path(socket: &Path) -> PathBuf {
    let mut p = socket.as_os_str().to_owned();
    p.push(".lock");
    PathBuf::from(p)
}

/// Takes the single-instance lock for `socket` (NORE-105).
pub fn lock(socket: &Path) -> Result<()> {
    let path = lock_path(socket);
    let f = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("opening {}", path.display()))?;
    // SAFETY: flock on a file descriptor we own.
    let r = unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if r != 0 {
        bail!(
            "noren is already running (socket {}); `noren msg reload` reloads it, or set {} to run another",
            socket.display(),
            noren_ipc::SOCKET_ENV
        );
    }
    let _ = LOCK.set(f);
    Ok(())
}

/// Binds the socket with mode 0600. We hold the lock, so an existing file is stale.
fn bind(path: &Path) -> Result<UnixListener> {
    let _ = std::fs::remove_file(path);
    // SAFETY: umask only changes this process's file creation mask; restored right after.
    let old = unsafe { libc::umask(0o177) };
    let l = std::os::unix::net::UnixListener::bind(path);
    // SAFETY: as above.
    unsafe { libc::umask(old) };
    let l = l.with_context(|| format!("binding {}", path.display()))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    l.set_nonblocking(true)?;
    Ok(UnixListener::from_std(l)?)
}

/// Starts the server and the signal handlers on `rt`.
pub fn start(rt: &tokio::runtime::Handle, socket: PathBuf) {
    let _ = SOCKET.set(socket.clone());
    let _g = rt.enter();
    match bind(&socket) {
        Ok(listener) => {
            tracing::info!(socket = %socket.display(), "listening");
            rt.spawn(serve(listener));
        }
        Err(e) => tracing::error!("{e:#}; `noren msg` won't work"),
    }
    rt.spawn(signals());
}

async fn serve(listener: UnixListener) {
    // SAFETY: getuid has no preconditions.
    let me = unsafe { libc::getuid() };
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            continue;
        };
        match stream.peer_cred() {
            Ok(c) if c.uid() == me => {
                tokio::spawn(connection(stream));
            }
            Ok(c) => tracing::warn!(uid = c.uid(), "refused a connection from another user"),
            Err(e) => tracing::warn!("couldn't read peer credentials: {e}"),
        }
    }
}

async fn connection(stream: UnixStream) {
    let (r, mut w) = stream.into_split();
    let mut lines = BufReader::new(r).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        if line.trim().is_empty() {
            continue;
        }
        let reply = match noren_ipc::decode_line::<Request>(&line) {
            Ok(Request::Subscribe) => {
                let (tx, mut rx) = mpsc::unbounded_channel::<Event>();
                noren_macos::on_main(move |_| {
                    with_app(|app| app.subscribers.push(tx));
                });
                let ok = noren_ipc::encode_line(&Reply::Ok(Response::Subscribed));
                if w.write_all(ok.as_bytes()).await.is_err() {
                    return;
                }
                while let Some(ev) = rx.recv().await {
                    if w.write_all(noren_ipc::encode_line(&ev).as_bytes())
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
                return;
            }
            Ok(req) => {
                let (tx, rx) = oneshot::channel();
                noren_macos::on_main(move |_| {
                    let mut reply = None;
                    let req2 = req.clone();
                    with_app(|app| reply = Some(app.handle_request(req2)));
                    let _ = tx.send(
                        reply.unwrap_or_else(|| Reply::Err("noren is busy; try again".into())),
                    );
                });
                rx.await
                    .unwrap_or_else(|_| Reply::Err("noren is shutting down".into()))
            }
            Err(e) => Reply::Err(format!("{e} (protocol {})", noren_ipc::PROTOCOL_VERSION)),
        };
        if w.write_all(noren_ipc::encode_line(&reply).as_bytes())
            .await
            .is_err()
        {
            return;
        }
    }
}

async fn signals() {
    use tokio::signal::unix::{signal, SignalKind};
    let (Ok(mut usr1), Ok(mut usr2), Ok(mut int), Ok(mut term), Ok(mut hup)) = (
        signal(SignalKind::user_defined1()),
        signal(SignalKind::user_defined2()),
        signal(SignalKind::interrupt()),
        signal(SignalKind::terminate()),
        signal(SignalKind::hangup()),
    ) else {
        tracing::error!("couldn't install signal handlers");
        return;
    };
    loop {
        let which = tokio::select! {
            _ = usr1.recv() => 1,
            _ = usr2.recv() => 2,
            _ = int.recv() => 0,
            _ = term.recv() => 0,
            _ = hup.recv() => 0,
        };
        noren_macos::on_main(move |mtm| {
            if which == 0 {
                tracing::info!("shutting down");
                shutdown(mtm);
                return;
            }
            with_app(|app| {
                let opts = app.bar_options();
                let action = if which == 1 {
                    opts.on_sigusr1
                } else {
                    opts.on_sigusr2
                };
                tracing::debug!("SIGUSR{which}: {action}");
                if action == "reload" {
                    app.reload();
                } else if let Err(e) = app.visibility_action(None, &action) {
                    tracing::warn!("SIGUSR{which}: {e}");
                }
            });
        });
    }
}

/// Stops everything and exits: modules (and their scripts) first, then the socket.
pub fn shutdown(mtm: noren_macos::MainThreadMarker) {
    let app = crate::bars::APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.take()));
    drop(app);
    if let Some(p) = SOCKET.get() {
        let _ = std::fs::remove_file(p);
    }
    noren_macos::app::quit(mtm);
}
