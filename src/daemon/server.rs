//! The Unix socket: newline-delimited JSON, peer uid checked before any byte (docs/PROTOCOL.md).

use super::engine::{Engine, Reply};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};

/// A line over 1 MiB closes the connection.
const MAX_LINE: u64 = 1024 * 1024;

pub async fn serve(engine: Arc<Engine>, listener: UnixListener) {
    let foreign_peer = engine.test_hooks && std::env::var("RUNDEV_TEST_FOREIGN_PEER").is_ok_and(|v| v == "1");
    loop {
        let Ok((stream, _)) = listener.accept().await else { continue };
        if foreign_peer || !same_user(&stream) {
            drop(stream);
            continue;
        }
        tokio::spawn(handle(engine.clone(), stream));
    }
}

/// The caller is trusted only as the daemon's own uid; the client name it sends is display only.
fn same_user(stream: &UnixStream) -> bool {
    let daemon_uid = unsafe { libc::getuid() };
    stream.peer_cred().map(|cred| cred.uid() == daemon_uid).unwrap_or(false)
}

/// One line, or `None` at end of stream or when the line is too long.
async fn read_message<R: AsyncBufReadExt + Unpin>(reader: &mut R) -> Option<Result<Value, String>> {
    let mut buf = Vec::new();
    let read = reader.take(MAX_LINE + 1).read_until(b'\n', &mut buf).await.ok()?;
    if read == 0 || buf.len() as u64 > MAX_LINE {
        return None;
    }
    Some(serde_json::from_slice::<Value>(&buf).map_err(|e| e.to_string()).and_then(|v| {
        if v["type"].is_string() { Ok(v) } else { Err("a message needs a type string".to_string()) }
    }))
}

async fn send<W: AsyncWriteExt + Unpin>(writer: &mut W, message: &Value) -> bool {
    let mut line = message.to_string();
    line.push('\n');
    writer.write_all(line.as_bytes()).await.is_ok()
}

fn with_req(mut message: Value, req: &Value) -> Value {
    if req.is_u64() {
        message["req"] = req.clone();
    }
    message
}

fn error(code: &str, message: &str, req: &Value) -> Value {
    with_req(json!({"type": "error", "code": code, "message": message}), req)
}

async fn handle(engine: Arc<Engine>, stream: UnixStream) {
    let (read_half, mut writer) = stream.into_split();
    let mut reader = BufReader::new(read_half);

    let hello = match read_message(&mut reader).await {
        Some(Ok(m)) if m["type"] == "hello" => m,
        Some(Ok(_)) | Some(Err(_)) => {
            send(&mut writer, &error("invalid", "the first message must be hello", &Value::Null)).await;
            return;
        }
        None => return,
    };
    if hello["protocol"]["major"].as_u64() != Some(1) {
        send(&mut writer, &error("version", "protocol major 1 required", &Value::Null)).await;
        return;
    }
    let name = match hello["client"].as_str() {
        Some(n @ ("tui" | "app" | "cli" | "probe")) => n.to_string(),
        _ => "probe".to_string(),
    };
    let pid = hello["pid"].as_u64().unwrap_or(0);

    // Subscribe before the snapshot so no event falls between them; the client drops
    // events with a seq at or below the snapshot's.
    let mut events = engine.subscribe();
    let client_id = engine.add_client(&name, pid).await;
    let ok = send(&mut writer, &engine.hello()).await && send(&mut writer, &engine.snapshot().await).await;
    let mut topics: HashSet<String> = HashSet::new();

    // Reads run in their own task: `read_until` is not cancel-safe, so it must not sit in `select!`.
    let (lines_tx, mut lines) = tokio::sync::mpsc::channel(16);
    let reader_task = tokio::spawn(async move {
        while let Some(message) = read_message(&mut reader).await {
            if lines_tx.send(message).await.is_err() {
                break;
            }
        }
    });

    if ok {
        loop {
            tokio::select! {
                message = lines.recv() => {
                    let Some(message) = message else { break };
                    let reply = match message {
                        Ok(m) => request(&engine, &name, &m, &mut topics).await,
                        Err(e) => error("invalid", &e, &Value::Null),
                    };
                    if !send(&mut writer, &reply).await { break; }
                }
                event = events.recv() => {
                    match event {
                        Ok(event) => {
                            if wants(&topics, &event) && !send(&mut writer, &event).await { break; }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                            // A slow client gets a fresh snapshot instead of the events it missed.
                            if !send(&mut writer, &engine.snapshot().await).await { break; }
                        }
                        Err(_) => break,
                    }
                }
            }
        }
    }
    reader_task.abort();
    if topics.contains("resources") {
        engine.resources.unsubscribe();
    }
    engine.remove_client(client_id).await;
}

/// `log` and `resources` events go only to their subscribers.
fn wants(topics: &HashSet<String>, event: &Value) -> bool {
    match event["kind"].as_str() {
        Some("resources") => topics.contains("resources"),
        Some("log") => event["source"].as_str().is_some_and(|s| topics.contains(&format!("logs:{s}"))),
        _ => true,
    }
}

async fn request(engine: &Engine, client: &str, m: &Value, topics: &mut HashSet<String>) -> Value {
    let req = &m["req"];
    match m["type"].as_str().unwrap_or_default() {
        "get_snapshot" => with_req(engine.snapshot().await, req),
        "subscribe" | "unsubscribe" => {
            let Some(list) = m["topics"].as_array() else { return error("invalid", "topics must be a list", req) };
            for topic in list.iter().filter_map(Value::as_str) {
                if m["type"] == "subscribe" {
                    if topics.insert(topic.to_string()) && topic == "resources" {
                        engine.resources.subscribe();
                    }
                } else if topics.remove(topic) && topic == "resources" {
                    engine.resources.unsubscribe();
                }
            }
            with_req(json!({"type": "ok"}), req)
        }
        "action" => reply(engine.action(client, m).await, req),
        "edit" => reply(engine.edit(m).await, req),
        "get_logs" => match engine.get_logs(m) {
            Ok(logs) => with_req(logs, req),
            Err((code, message)) => error(code, &message, req),
        },
        "get_stats" if engine.test_hooks => with_req(engine.stats(), req),
        "test_event" if engine.test_hooks => {
            // Stand-ins for the session events the daemon polls for (daemon/session.rs).
            if matches!(m["event"].as_str(), Some("screen_lock" | "sleep")) {
                crate::core::process::forget_cloak_unlocks();
            }
            with_req(json!({"type": "ok"}), req)
        }
        other => error("invalid", &format!("unknown request type {other:?}"), req),
    }
}

fn reply(outcome: Reply, req: &Value) -> Value {
    match outcome {
        Reply::Ok(message) => with_req(message, req),
        Reply::Error { code, message, extra } => {
            let mut e = error(code, &message, req);
            if let Some(obj) = e.as_object_mut() {
                obj.extend(extra);
            }
            e
        }
    }
}
