//! The CLI side of the daemon protocol: a blocking connection that sends `hello` as `cli`,
//! and starts the daemon first when it is not running (unless `RUNDEV_AUTOSTART=0`).

use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::time::{Duration, Instant};

const DAEMON_START_LIMIT: Duration = Duration::from_secs(10);

pub struct Client {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
    next_req: u64,
}

/// The daemon is not reachable, or speaks another protocol major. The CLI exits 3 on this.
#[derive(Debug)]
pub struct Unreachable(pub String);

impl std::fmt::Display for Unreachable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Unreachable {}

fn socket_path() -> std::path::PathBuf {
    crate::core::config::config_dir().join("rundev.sock")
}

fn autostart_enabled() -> bool {
    std::env::var("RUNDEV_AUTOSTART").map_or(true, |v| v != "0")
}

/// Start `rundev daemon` detached from this terminal and wait for its socket.
fn start_daemon() -> Result<UnixStream> {
    let exe = std::env::current_exe()?;
    let log = crate::core::config::config_dir().join("daemon.log");
    std::fs::create_dir_all(crate::core::config::config_dir())?;
    let stderr = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)?;
    std::process::Command::new(exe)
        .arg("daemon")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(stderr)
        .process_group(0)
        .spawn()?;
    let until = Instant::now() + DAEMON_START_LIMIT;
    loop {
        if let Ok(stream) = UnixStream::connect(socket_path()) {
            return Ok(stream);
        }
        if Instant::now() >= until {
            bail!(
                "the daemon did not start; see {}",
                crate::core::config::config_dir()
                    .join("daemon.log")
                    .display()
            );
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Make sure a daemon answers on the socket, starting one unless `RUNDEV_AUTOSTART=0`.
pub fn ensure_daemon() -> Result<()> {
    if UnixStream::connect(socket_path()).is_ok() {
        return Ok(());
    }
    if !autostart_enabled() {
        return Err(
            Unreachable("rundev daemon is not running (RUNDEV_AUTOSTART=0)".to_string()).into(),
        );
    }
    start_daemon()
        .map(drop)
        .map_err(|e| Unreachable(e.to_string()).into())
}

impl Client {
    pub fn connect() -> Result<Self> {
        let stream = match UnixStream::connect(socket_path()) {
            Ok(stream) => stream,
            Err(_) if autostart_enabled() => {
                start_daemon().map_err(|e| Unreachable(e.to_string()))?
            }
            Err(e) => {
                return Err(Unreachable(format!("rundev daemon is not reachable: {e}")).into())
            }
        };
        let writer = stream.try_clone()?;
        let mut client = Client {
            reader: BufReader::new(stream),
            writer,
            next_req: 1,
        };
        client.send(
            &json!({"type": "hello", "protocol": {"major": 1, "minor": 0}, "client": "cli",
            "version": crate::core::version::current(), "pid": std::process::id()}),
        )?;
        let hello = client.read()?;
        if hello["type"] == "error" || hello["protocol"]["major"] != 1 {
            return Err(Unreachable("Update Run.dev".to_string()).into());
        }
        Ok(client)
    }

    fn send(&mut self, message: &Value) -> Result<()> {
        writeln!(self.writer, "{message}")
            .map_err(|e| Unreachable(format!("rundev daemon closed the connection: {e}")).into())
    }

    fn read(&mut self) -> Result<Value> {
        let mut line = String::new();
        if self.reader.read_line(&mut line)? == 0 {
            return Err(Unreachable("rundev daemon closed the connection".to_string()).into());
        }
        serde_json::from_str(&line).map_err(|e| anyhow!("bad message from the daemon: {e}"))
    }

    /// Send one request and return the reply with its `req` (an `error` reply is returned too).
    pub fn request(&mut self, mut message: Value) -> Result<Value> {
        let req = self.next_req;
        self.next_req += 1;
        message["req"] = json!(req);
        self.send(&message)?;
        loop {
            let reply = self.read()?;
            // An error with no `req` refuses the whole connection, so it answers this request too.
            let refuses_connection = reply["type"] == "error" && reply.get("req").is_none();
            if reply["req"] == req || refuses_connection {
                return Ok(reply);
            }
        }
    }
}
