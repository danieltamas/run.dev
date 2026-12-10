//! Daemon start checks: the single-instance lock and the proxy port binds.
//! Both run before the daemon touches any service, so a refused start changes nothing.

use anyhow::{anyhow, Result};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, Write};
use std::os::unix::io::AsRawFd;
use std::path::Path;

/// Held for the daemon's lifetime; the kernel releases the `flock` when the process exits.
pub struct InstanceLock {
    _file: File,
}

/// Take `<config dir>/daemon.lock`. A second daemon gets the first one's pid in the error.
pub fn take_lock(config_dir: &Path) -> Result<InstanceLock> {
    let path = config_dir.join("daemon.lock");
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)?;
    let locked = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0;
    if !locked {
        let mut text = String::new();
        let _ = file.read_to_string(&mut text);
        let pid = text.trim();
        return Err(anyhow!(
            "rundev daemon is already running (pid {})",
            if pid.is_empty() { "unknown" } else { pid }
        ));
    }
    file.set_len(0)?;
    file.rewind()?;
    write!(file, "{}", std::process::id())?;
    file.flush()?;
    Ok(InstanceLock { _file: file })
}

/// Bind one proxy port on 127.0.0.1. `0` picks a free port. A held port names its holder.
pub fn bind_proxy_port(port: u16) -> Result<std::net::TcpListener> {
    match std::net::TcpListener::bind(("127.0.0.1", port)) {
        Ok(listener) => {
            listener.set_nonblocking(true)?;
            Ok(listener)
        }
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            Err(anyhow!(held_port_message(port)))
        }
        Err(e) => Err(anyhow!("cannot bind port {port}: {e}")),
    }
}

/// `port <port> is held by <process name> (pid <n>)`, or a plain message when the holder is unknown.
fn held_port_message(port: u16) -> String {
    let Some(pid) = listening_pid(port) else {
        return format!("port {port} is held by another process");
    };
    let name = process_name(pid).unwrap_or_else(|| "an unknown process".to_string());
    let message = format!("port {port} is held by {name} (pid {pid})");
    // A 0.3.x dashboard runs its own proxy; the daemon must not fight it for the port.
    if name == "rundev" || name == "run.dev" {
        format!("{message}\nquit that rundev dashboard, then start the daemon again")
    } else {
        message
    }
}

fn listening_pid(port: u16) -> Option<u32> {
    // macOS ships lsof in /usr/sbin, which a launchd PATH has but the tool search path does not.
    let lsof = ["/usr/sbin/lsof", "/usr/bin/lsof"]
        .into_iter()
        .find(|p| Path::new(p).exists())?;
    let out = std::process::Command::new(lsof)
        .args(["-nP", "-t", &format!("-iTCP:{port}"), "-sTCP:LISTEN"])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find_map(|l| l.trim().parse().ok())
}

fn process_name(pid: u32) -> Option<String> {
    let out = std::process::Command::new("/bin/ps")
        .args(["-p", &pid.to_string(), "-o", "comm="])
        .output()
        .ok()?;
    let comm = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let name = Path::new(&comm).file_name()?.to_string_lossy().to_string();
    (!name.is_empty()).then_some(name)
}
