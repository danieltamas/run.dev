//! The TUI's connection to the daemon: requests go out through a writer task, every message
//! that comes in (replies, snapshots, events) lands on one channel the event loop reads.

use anyhow::{bail, Result};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

pub struct DaemonLink {
    outgoing: UnboundedSender<Value>,
    next_req: AtomicU64,
}

impl DaemonLink {
    /// Connect as `tui` (starting the daemon when it is not running) and send `hello`.
    pub async fn connect() -> Result<(Self, UnboundedReceiver<Value>)> {
        let socket = crate::core::config::config_dir().join("rundev.sock");
        let stream = match UnixStream::connect(&socket).await {
            Ok(stream) => stream,
            Err(_) => {
                crate::client::ensure_daemon()?;
                UnixStream::connect(&socket).await?
            }
        };
        let (read_half, mut write_half) = stream.into_split();
        let (outgoing, mut to_send) = unbounded_channel::<Value>();
        let (incoming, received) = unbounded_channel::<Value>();

        tokio::spawn(async move {
            while let Some(message) = to_send.recv().await {
                let mut line = message.to_string();
                line.push('\n');
                if write_half.write_all(line.as_bytes()).await.is_err() {
                    break;
                }
            }
        });
        tokio::spawn(async move {
            let mut lines = BufReader::new(read_half).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if let Ok(message) = serde_json::from_str::<Value>(&line) {
                    if incoming.send(message).is_err() {
                        break;
                    }
                }
            }
            // A closed channel tells the event loop the daemon went away.
        });

        let link = Self { outgoing, next_req: AtomicU64::new(1) };
        link.post(json!({"type": "hello", "protocol": {"major": 1, "minor": 0}, "client": "tui",
            "version": crate::core::version::current(), "pid": std::process::id()}));
        Ok((link, received))
    }

    fn post(&self, message: Value) {
        let _ = self.outgoing.send(message);
    }

    /// Send a request and return its `req`, so the reply can be matched when it arrives.
    pub fn request(&self, mut message: Value) -> u64 {
        let req = self.next_req.fetch_add(1, Ordering::Relaxed);
        message["req"] = json!(req);
        self.post(message);
        req
    }

    pub fn action(&self, action: &str, target: Value, args: Value) -> u64 {
        let id = match (target["project"].as_str(), target["service"].as_str()) {
            (Some(p), Some(s)) => format!("{action}:{p}/{s}"),
            (Some(p), None) => format!("{action}:{p}"),
            _ => action.to_string(),
        };
        let mut message = json!({"type": "action", "action": action, "id": id, "target": target});
        if args.is_object() {
            message["args"] = args;
        }
        self.request(message)
    }
}

/// The first daemon message must be its `hello` with protocol major 1.
pub fn check_hello(message: &Value) -> Result<()> {
    if message["type"] == "hello" && message["protocol"]["major"] == 1 {
        return Ok(());
    }
    bail!("Update Run.dev")
}
