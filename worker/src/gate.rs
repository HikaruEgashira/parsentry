//! `parsentry web-gate`: the local screen on demand.
//!
//! The service manager owns the loopback port (launchd `Sockets`, systemd socket units) and
//! starts the gate on the first connection. The gate starts the screen (`bun src/server.ts`)
//! on a unix socket under `$PARSENTRY_HOME`, relays each connection to it, and when no
//! connection has been open for `idle`, stops the screen and exits. The service manager
//! listens again, so while nobody looks at the screen no parsentry process runs.
//!
//! The gate relays bytes and decides nothing: the screen still checks Host (DNS rebinding)
//! and `x-parsentry` (CSRF) on every request. The port stays loopback-only because the gate
//! only accepts on the socket it was handed or on a loopback address it binds itself.

use anyhow::{Context, Result, bail};
use std::io;
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub struct Gate {
    /// The screen's command (`bun src/server.ts`) and its working directory.
    pub command: Vec<String>,
    pub dir: PathBuf,
    pub home: PathBuf,
    pub idle: Duration,
    /// Bound only when no socket was handed over (a manual run).
    pub fallback: SocketAddr,
}

struct State {
    child: Option<Child>,
    last: Instant,
}

/// The listening socket the service manager handed over, if any.
fn activated() -> Result<Option<TcpListener>> {
    use std::os::fd::FromRawFd;
    // systemd: LISTEN_PID is ours and the sockets start at fd 3.
    if std::env::var("LISTEN_PID")
        .ok()
        .and_then(|p| p.parse::<u32>().ok())
        == Some(std::process::id())
        && std::env::var("LISTEN_FDS")
            .ok()
            .and_then(|n| n.parse::<u32>().ok())
            .unwrap_or(0)
            >= 1
    {
        // SAFETY: fd 3 is the first socket systemd passed to this process.
        return Ok(Some(unsafe { TcpListener::from_raw_fd(3) }));
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::raw::{c_char, c_int, c_void};
        unsafe extern "C" {
            fn launch_activate_socket(
                name: *const c_char,
                fds: *mut *mut c_int,
                cnt: *mut usize,
            ) -> c_int;
            fn free(p: *mut c_void);
        }
        let mut fds: *mut c_int = std::ptr::null_mut();
        let mut cnt: usize = 0;
        // SAFETY: the name is NUL-terminated; on success launchd allocates `fds` for us to free.
        let rc = unsafe { launch_activate_socket(c"web".as_ptr(), &mut fds, &mut cnt) };
        if rc == 0 && cnt >= 1 && !fds.is_null() {
            // SAFETY: `fds` holds `cnt` descriptors; the extra ones (if any) stay open and unused.
            let fd = unsafe { *fds };
            unsafe { free(fds.cast()) };
            return Ok(Some(unsafe { TcpListener::from_raw_fd(fd) }));
        }
        // ESRCH / ENOENT: not started by launchd with a `web` socket.
    }
    Ok(None)
}

impl Gate {
    fn socket(&self) -> PathBuf {
        self.home.join("web.sock")
    }

    /// The screen's unix socket, starting the screen when it is not running.
    fn upstream(&self, st: &Mutex<State>) -> Result<UnixStream> {
        let sock = self.socket();
        // sun_path holds 104 bytes on macOS (108 on Linux), NUL included.
        if sock.as_os_str().len() >= 104 {
            bail!(
                "{} is too long for a unix socket: use a shorter PARSENTRY_HOME",
                sock.display()
            );
        }
        {
            let mut s = st.lock().unwrap();
            let running = matches!(s.child.as_mut().map(|c| c.try_wait()), Some(Ok(None)));
            if !running {
                let _ = std::fs::remove_file(&sock);
                let (prog, args) = self.command.split_first().context("empty screen command")?;
                let child = Command::new(prog)
                    .args(args)
                    .current_dir(&self.dir)
                    .env("PARSENTRY_SOCKET", &sock)
                    .env("PARSENTRY_HOME", &self.home)
                    .spawn()
                    .with_context(|| format!("starting the screen: {}", self.command.join(" ")))?;
                s.child = Some(child);
            }
        }
        // A cold start includes building the screen when its sources changed.
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            match UnixStream::connect(&sock) {
                Ok(u) => return Ok(u),
                Err(e) if Instant::now() < deadline => {
                    let mut s = st.lock().unwrap();
                    if let Some(Ok(Some(status))) = s.child.as_mut().map(|c| c.try_wait()) {
                        s.child = None;
                        bail!("the screen exited ({status}) before listening: {e}");
                    }
                    drop(s);
                    thread::sleep(Duration::from_millis(50));
                }
                Err(e) => bail!("the screen did not listen on {}: {e}", sock.display()),
            }
        }
    }

    fn stop(&self, st: &Mutex<State>) {
        if let Some(mut c) = st.lock().unwrap().child.take() {
            #[cfg(unix)]
            {
                unsafe extern "C" {
                    fn kill(pid: i32, sig: i32) -> i32;
                }
                // SAFETY: plain kill(2) on our own child; SIGTERM lets it close the database.
                unsafe { kill(c.id() as i32, 15) };
                let until = Instant::now() + Duration::from_secs(5);
                while Instant::now() < until {
                    if matches!(c.try_wait(), Ok(Some(_))) {
                        break;
                    }
                    thread::sleep(Duration::from_millis(50));
                }
            }
            let _ = c.kill();
            let _ = c.wait();
        }
        let _ = std::fs::remove_file(self.socket());
    }

    pub fn run(self) -> Result<()> {
        let listener = match activated()? {
            Some(l) => l,
            None => {
                if !self.fallback.ip().is_loopback() {
                    bail!("web-gate listens on loopback only, not {}", self.fallback);
                }
                TcpListener::bind(self.fallback)
                    .with_context(|| format!("binding {}", self.fallback))?
            }
        };
        listener.set_nonblocking(false)?;
        let gate = Arc::new(self);
        let st = Arc::new(Mutex::new(State {
            child: None,
            last: Instant::now(),
        }));
        let open = Arc::new(AtomicUsize::new(0));

        {
            let (gate, st, open) = (gate.clone(), st.clone(), open.clone());
            thread::spawn(move || {
                loop {
                    thread::sleep(Duration::from_secs(1));
                    let idle = st.lock().unwrap().last.elapsed();
                    if open.load(Ordering::SeqCst) == 0 && idle >= gate.idle {
                        gate.stop(&st);
                        std::process::exit(0);
                    }
                }
            });
        }

        for conn in listener.incoming() {
            let client = match conn {
                Ok(c) => c,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e.into()),
            };
            open.fetch_add(1, Ordering::SeqCst);
            st.lock().unwrap().last = Instant::now();
            let (gate, st, open) = (gate.clone(), st.clone(), open.clone());
            thread::spawn(move || {
                match gate.upstream(&st) {
                    Ok(up) => relay(client, up),
                    Err(e) => {
                        eprintln!("web-gate: {e:#}");
                        let _ = io::Write::write_all(
                            &mut &client,
                            b"HTTP/1.1 503 Service Unavailable\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
                        );
                    }
                }
                st.lock().unwrap().last = Instant::now();
                open.fetch_sub(1, Ordering::SeqCst);
            });
        }
        Ok(())
    }
}

/// Copy bytes both ways until both sides are done.
fn relay(client: TcpStream, up: UnixStream) {
    let (c2, u2) = match (client.try_clone(), up.try_clone()) {
        (Ok(c), Ok(u)) => (c, u),
        _ => return,
    };
    let back = thread::spawn(move || {
        let (mut u, mut c) = (u2, c2);
        let _ = io::copy(&mut u, &mut c);
        let _ = c.shutdown(Shutdown::Write);
    });
    let (mut c, mut u) = (client, up);
    let _ = io::copy(&mut c, &mut u);
    // Browsers do not half-close: EOF means the client went away (a closed tab's event
    // stream included), so end the upstream side too rather than wait for its next write.
    let _ = u.shutdown(Shutdown::Both);
    let _ = back.join();
}

/// Default screen command: `bun src/server.ts` in `<repo>/web`.
pub fn default_dir(exe: &Path) -> Option<PathBuf> {
    // target/release/parsentry → <repo>/web
    exe.ancestors()
        .nth(3)
        .map(|r| r.join("web"))
        .filter(|d| d.join("src/server.ts").is_file())
}
