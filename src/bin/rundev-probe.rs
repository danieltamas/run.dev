//! `rundev-probe`: a minimal protocol client for the acceptance tests and `scripts/e2e.sh`.
//!
//!   rundev-probe [--client <name>] hello
//!   rundev-probe [--client <name>] request '<json>'
//!   rundev-probe [--client <name>] watch [--subscribe <topic>]... [--count <n>] [--timeout-ms <n>]
//!   rundev-probe roundtrip <fixture>
//!
//! Exit codes: 0 success, 1 an `error` reply or a watch timeout before `--count`, 2 usage,
//! 3 daemon unreachable or a different protocol major ("Update Run.dev").

#[path = "../protocol.rs"]
mod protocol;

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn config_dir() -> PathBuf {
    match std::env::var_os("RUNDEV_HOME") {
        Some(home) if !home.is_empty() => PathBuf::from(home),
        _ => dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("rundev"),
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

struct Connection {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
}

impl Connection {
    /// Connect and send `hello`. Returns the daemon `hello`, or the exit code to stop with.
    fn open(client: &str) -> Result<(Self, Value), ExitCode> {
        let stream = UnixStream::connect(config_dir().join("rundev.sock")).map_err(|e| {
            eprintln!("rundev daemon is not reachable: {e}");
            ExitCode::from(3)
        })?;
        let writer = stream.try_clone().map_err(|_| ExitCode::from(3))?;
        let mut conn = Connection {
            reader: BufReader::new(stream),
            writer,
        };
        let hello = json!({"type": "hello", "protocol": {"major": 1, "minor": 0}, "client": client,
            "version": env!("CARGO_PKG_VERSION"), "pid": std::process::id()});
        conn.send(&hello).map_err(|_| ExitCode::from(3))?;
        let reply = conn.read(None).ok_or_else(|| {
            eprintln!("rundev daemon closed the connection");
            ExitCode::from(3)
        })?;
        if reply["type"] == "hello" && reply["protocol"]["major"] != 1 {
            eprintln!("Update Run.dev");
            return Err(ExitCode::from(3));
        }
        if reply["type"] == "error" {
            println!("{reply}");
            return Err(ExitCode::from(if reply["code"] == "version" {
                3
            } else {
                1
            }));
        }
        Ok((conn, reply))
    }

    fn send(&mut self, message: &Value) -> std::io::Result<()> {
        writeln!(self.writer, "{message}")
    }

    /// The next message, or `None` at end of stream, on a bad line or when `deadline` passes.
    fn read(&mut self, deadline: Option<Instant>) -> Option<Value> {
        let timeout = deadline.map(|d| {
            d.saturating_duration_since(Instant::now())
                .max(Duration::from_millis(1))
        });
        self.reader.get_ref().set_read_timeout(timeout).ok()?;
        let mut line = String::new();
        match self.reader.read_line(&mut line) {
            Ok(0) | Err(_) => None,
            Ok(_) => serde_json::from_str(&line).ok(),
        }
    }
}

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut client = "probe".to_string();
    if args.first().map(String::as_str) == Some("--client") && args.len() >= 2 {
        client = args[1].clone();
        args.drain(..2);
    }
    match args.first().map(String::as_str) {
        Some("hello") => hello(&client),
        Some("request") if args.len() == 2 => request(&client, &args[1]),
        Some("watch") => watch(&client, &args[1..]),
        Some("roundtrip") if args.len() == 2 => roundtrip(&args[1]),
        _ => {
            eprintln!("usage: rundev-probe [--client <name>] hello | request '<json>' | watch [--subscribe <topic>]... [--count <n>] [--timeout-ms <n>]");
            ExitCode::from(2)
        }
    }
}

fn hello(client: &str) -> ExitCode {
    match Connection::open(client) {
        Ok((_, hello)) => {
            println!("{hello}");
            ExitCode::SUCCESS
        }
        Err(code) => code,
    }
}

fn request(client: &str, text: &str) -> ExitCode {
    let Ok(mut message) = serde_json::from_str::<Value>(text) else {
        eprintln!("request: not a JSON object");
        return ExitCode::from(2);
    };
    if !message.is_object() {
        eprintln!("request: not a JSON object");
        return ExitCode::from(2);
    }
    if message.get("req").is_none() {
        message["req"] = json!(1);
    }
    let req = message["req"].clone();
    let (mut conn, _) = match Connection::open(client) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    if conn.send(&message).is_err() {
        return ExitCode::from(3);
    }
    let deadline = Instant::now() + Duration::from_secs(60);
    while let Some(reply) = conn.read(Some(deadline)) {
        if reply["req"] == req {
            println!("{reply}");
            return if reply["type"] == "error" {
                ExitCode::from(1)
            } else {
                ExitCode::SUCCESS
            };
        }
    }
    eprintln!("no reply to req {req}");
    ExitCode::from(3)
}

fn watch(client: &str, args: &[String]) -> ExitCode {
    let mut topics = vec![];
    let mut count: Option<u64> = None;
    let mut timeout_ms: u64 = 10_000;
    let mut i = 0;
    while i < args.len() {
        let value = args.get(i + 1);
        match (args[i].as_str(), value) {
            ("--subscribe", Some(v)) => topics.push(v.clone()),
            ("--count", Some(v)) => count = v.parse().ok(),
            ("--timeout-ms", Some(v)) => timeout_ms = v.parse().unwrap_or(timeout_ms),
            _ => {
                eprintln!("watch: unknown argument {}", args[i]);
                return ExitCode::from(2);
            }
        }
        i += 2;
    }
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let (mut conn, hello) = match Connection::open(client) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let mut stdout = std::io::stdout();
    let mut seen: u64 = 0;
    let mut print = |msg: &Value| {
        let _ = writeln!(stdout, "{}", json!({"recv_ms": now_ms(), "msg": msg}));
        let _ = stdout.flush();
        seen += 1;
        count.is_some_and(|n| seen >= n)
    };
    if print(&hello) {
        return ExitCode::SUCCESS;
    }
    if !topics.is_empty()
        && conn
            .send(&json!({"type": "subscribe", "req": 1, "topics": topics}))
            .is_err()
    {
        return ExitCode::from(3);
    }
    while let Some(msg) = conn.read(Some(deadline)) {
        if print(&msg) {
            return ExitCode::SUCCESS;
        }
    }
    if count.is_some() {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

/// Decode a fixture into the Rust protocol types and print the re-encoded JSON. The direction
/// comes from the fixture name (`client.*` or `daemon.*`).
fn roundtrip(path: &str) -> ExitCode {
    let Ok(text) = std::fs::read_to_string(path) else {
        eprintln!("roundtrip: cannot read {path}");
        return ExitCode::from(1);
    };
    let name = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    match protocol::roundtrip(&text, !name.starts_with("client.")) {
        Ok(value) => {
            println!("{value}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("roundtrip: {path}: {e}");
            ExitCode::from(1)
        }
    }
}
